//! Turns what the student says into text to check before sending, with Deepgram and a key of their own.

use serde_json::Value;
use std::time::Duration;

/// Speech needs no more, and it uploads three times as fast as what microphones give.
pub const RATE: u32 = 16_000;
const SERVICE: &str = "https://api.deepgram.com";
/// The student may mix languages, so it isn't told one. Opted out of training on what is sent.
const QUERY: &str = "/v1/listen?model=nova-3&language=multi&smart_format=true&mip_opt_out=true";

/// Mono samples at any rate, as a sound file at `RATE`.
pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let step = rate as f64 / RATE as f64;
    let long = (samples.len() as f64 / step) as usize;
    let data: Vec<u8> = (0..long)
        .flat_map(|i| {
            // The mean of the samples that each one stands for, so that high sounds don't turn into noise.
            let from = (i as f64 * step) as usize;
            let to = (((i + 1) as f64 * step) as usize).clamp(from + 1, samples.len().max(from + 1));
            let part = samples.get(from..to).unwrap_or(&[]);
            let mean = part.iter().sum::<f32>() / part.len().max(1) as f32;
            ((mean.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes()
        })
        .collect();
    let size = data.len() as u32;
    let mut file = Vec::with_capacity(44 + data.len());
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes()); // plain samples
    file.extend(1u16.to_le_bytes()); // one channel
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(2u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(data);
    file
}

pub async fn transcribe(key: &str, wav: Vec<u8>) -> Result<String, String> {
    ask(SERVICE, key, wav).await
}

async fn ask(service: &str, key: &str, wav: Vec<u8>) -> Result<String, String> {
    let http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(180)).build().map_err(|e| e.to_string())?;
    let answer = http
        .post(format!("{service}{QUERY}"))
        .header("Authorization", format!("Token {key}"))
        .header("Content-Type", "audio/wav")
        .body(wav)
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "Deepgram took too long to answer.".to_string() } else { "Deepgram can't be reached. Check the connection.".to_string() })?;
    let status = answer.status();
    let body: Value = answer.json().await.unwrap_or_default();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => "Deepgram refused the key. Check it in Settings, Providers.".into(),
            402 => "The Deepgram account has no credit left.".into(),
            429 => "Deepgram is getting too many requests. Try again in a moment.".into(),
            code => format!("Deepgram answered with an error ({code}): {}", body["err_msg"].as_str().unwrap_or("no details")),
        });
    }
    let text = body.pointer("/results/channels/0/alternatives/0/transcript").and_then(Value::as_str).ok_or("Deepgram's answer could not be read.")?.trim();
    if text.is_empty() {
        return Err("No words were heard.".into());
    }
    Ok(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn a_recording_becomes_a_sound_file() {
        let second: Vec<f32> = (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let file = wav(&second, 48_000);
        assert_eq!(file.len(), 44 + 32_000);
        assert_eq!((&file[..4], &file[8..16], &file[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        let samples: Vec<i16> = file[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let turns = samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((438..=441).contains(&turns), "the same note: {turns}");
        assert!((15_000..=16_400).contains(samples.iter().max().unwrap()), "as loud");
        // Rates that don't divide, a slower one, too loud, and nothing.
        assert_eq!(wav(&vec![0.1; 44_100], 44_100).len(), 44 + 32_000);
        assert_eq!(wav(&vec![0.1; 8_000], 8_000).len(), 44 + 32_000);
        assert_eq!(wav(&[9.0; 3], 48_000)[44..], i16::MAX.to_le_bytes());
        assert_eq!(wav(&[], 48_000).len(), 44);
    }

    async fn answering(status: &'static str, body: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let place = format!("http://{}", listener.local_addr().unwrap());
        let asked = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).await.unwrap();
            stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        (place, asked)
    }

    #[tokio::test]
    async fn it_asks_deepgram() {
        let (place, asked) = answering("200 OK", r#"{"results":{"channels":[{"alternatives":[{"transcript":" Perché h è 4? "}]}]}}"#).await;
        assert_eq!(ask(&place, "secret", vec![1]).await.unwrap(), "Perché h è 4?");
        let asked = asked.await.unwrap().to_lowercase();
        assert!(asked.starts_with("post /v1/listen?model=nova-3&language=multi"));
        assert!(asked.contains("mip_opt_out=true") && asked.contains("authorization: token secret") && asked.contains("content-type: audio/wav"));

        let (place, _) = answering("200 OK", r#"{"results":{"channels":[{"alternatives":[{"transcript":""}]}]}}"#).await;
        assert!(ask(&place, "k", vec![]).await.unwrap_err().contains("No words"));
        let (place, _) = answering("401 Unauthorized", r#"{"err_code":"INVALID_AUTH","err_msg":"Invalid credentials."}"#).await;
        assert!(ask(&place, "k", vec![]).await.unwrap_err().contains("refused the key"));
        let (place, _) = answering("400 Bad Request", r#"{"err_msg":"corrupt or unsupported data"}"#).await;
        assert!(ask(&place, "k", vec![]).await.unwrap_err().contains("corrupt"));
        assert!(ask("http://127.0.0.1:1", "k", vec![]).await.unwrap_err().contains("reached"));
    }
}
