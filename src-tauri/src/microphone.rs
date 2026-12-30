//! Records from the system's microphone. Not from the web view, whose own way in isn't there on every system.

use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Data, Error, ErrorKind, FromSample, Sample, SampleFormat, SizedSample,
};
use serde::Serialize;
use std::{
    sync::{mpsc, Arc, Mutex},
    thread::JoinHandle,
    time::Duration,
};

/// Longer than anyone dictates at once, and it keeps a forgotten recording from filling the memory.
const LONGEST: usize = 10 * 60;

/// Told to the window many times a second.
#[derive(Clone, Debug, Serialize)]
pub struct Hearing {
    /// How loud it is, from 0 to 1.
    pub level: f32,
    pub seconds: f32,
    /// It has stopped by itself, and why.
    pub ended: Option<String>,
}

#[derive(Default)]
struct Heard {
    samples: Vec<f32>,
    /// Up to where the level has been told.
    told: usize,
    problem: Option<String>,
}

pub struct Recording {
    heard: Arc<Mutex<Heard>>,
    rate: u32,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Recording {
    /// Waits until the microphone is open.
    pub fn start(tell: impl Fn(Hearing) + Send + 'static) -> Result<Self, String> {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let (stop, stopped) = mpsc::channel();
        let (opened, open) = mpsc::channel();
        let theirs = heard.clone();
        // A stream has to stay on the thread that made it.
        let thread = std::thread::spawn(move || {
            let (stream, rate) = match listen(theirs.clone()) {
                Ok(listening) => listening,
                Err(e) => return drop(opened.send(Err(e))),
            };
            let _ = opened.send(Ok(rate));
            while stopped.recv_timeout(Duration::from_millis(60)) == Err(mpsc::RecvTimeoutError::Timeout) {
                let mut heard = theirs.lock().unwrap();
                let level = loudness(&heard.samples[heard.told..]);
                heard.told = heard.samples.len();
                let full = heard.told >= LONGEST * rate as usize;
                let ended = heard.problem.take().or_else(|| full.then(|| "A recording can last 10 minutes, so it has stopped.".into()));
                let seconds = heard.told as f32 / rate as f32;
                drop(heard);
                let over = ended.is_some();
                tell(Hearing { level, seconds, ended });
                if over {
                    break;
                }
            }
            drop(stream);
        });
        let rate = open.recv().map_err(|_| "The microphone could not be opened.")??;
        Ok(Self { heard, rate, stop: Some(stop), thread: Some(thread) })
    }

    /// The samples, and how many there are in a second.
    pub fn finish(mut self) -> (Vec<f32>, u32) {
        self.end();
        (std::mem::take(&mut self.heard.lock().unwrap().samples), self.rate)
    }

    fn end(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The microphone is let go whatever happens.
impl Drop for Recording {
    fn drop(&mut self) {
        self.end();
    }
}

fn explain(e: Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "The app isn't allowed to use the microphone. Allow it in the system's privacy settings.".into(),
        ErrorKind::DeviceBusy => "Another program is using the microphone.".into(),
        ErrorKind::DeviceNotAvailable => "The microphone isn't there any more.".into(),
        _ => format!("The microphone can't be used: {e}"),
    }
}

fn listen(heard: Arc<Mutex<Heard>>) -> Result<(cpal::Stream, u32), String> {
    let device = cpal::default_host().default_input_device().ok_or("No microphone was found.")?;
    let config = device.default_input_config().map_err(explain)?;
    let (rate, channels, format) = (config.sample_rate(), config.channels() as usize, config.sample_format());
    let read: fn(&Data, usize, &mut Vec<f32>) = match format {
        SampleFormat::F32 => take::<f32>,
        SampleFormat::F64 => take::<f64>,
        SampleFormat::I8 => take::<i8>,
        SampleFormat::I16 => take::<i16>,
        SampleFormat::I24 => take::<cpal::I24>,
        SampleFormat::I32 => take::<i32>,
        SampleFormat::U8 => take::<u8>,
        SampleFormat::U16 => take::<u16>,
        SampleFormat::U32 => take::<u32>,
        other => return Err(format!("The microphone uses a format that isn't supported ({other}).")),
    };
    let failing = heard.clone();
    let stream = device
        .build_input_stream_raw(
            config.into(),
            format,
            move |data, _| {
                let mut heard = heard.lock().unwrap();
                if heard.samples.len() < LONGEST * rate as usize {
                    read(data, channels, &mut heard.samples);
                }
            },
            move |e| {
                // These pass by themselves: the first two only lose an instant.
                if !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied) {
                    failing.lock().unwrap().problem = Some(explain(e));
                }
            },
            None,
        )
        .map_err(explain)?;
    stream.play().map_err(explain)?;
    Ok((stream, rate))
}

/// All channels as one.
fn take<T: SizedSample>(data: &Data, channels: usize, to: &mut Vec<f32>)
where
    f32: FromSample<T>,
{
    let Some(data) = data.as_slice::<T>() else { return };
    to.extend(data.chunks(channels.max(1)).map(|c| c.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / c.len() as f32));
}

/// As ears hear it: silence is 0, and a voice near the microphone about two thirds.
fn loudness(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    ((10.0 * power.max(1e-9).log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn louder_is_higher() {
        assert_eq!((loudness(&[]), loudness(&[0.0; 9])), (0.0, 0.0));
        assert!(loudness(&[0.01; 9]) < loudness(&[0.1; 9]) && loudness(&[1.0; 9]) == 1.0);
    }

    /// With a file instead of a microphone: `cargo test -p bid microphone -- --ignored`, alone.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "replaces the sound system of the whole process"]
    fn it_records() {
        let dir = std::env::temp_dir().join(format!("bid-voice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sound, settings) = (dir.join("in.raw"), dir.join("alsa.conf"));
        std::fs::write(&sound, 8000i16.to_le_bytes().repeat(4_000_000)).unwrap();
        std::fs::write(&settings, format!("pcm.!default {{ type file slave.pcm {{ type null }} file /dev/null infile {} format raw }}\nctl.!default {{ type hw card 0 }}\n", sound.display())).unwrap();
        std::env::set_var("ALSA_CONFIG_PATH", &settings);
        let (tell, told) = mpsc::channel();
        let recording = Recording::start(move |h| drop(tell.send(h))).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let (samples, rate) = recording.finish();
        let told: Vec<Hearing> = told.try_iter().collect();
        println!("{} samples at {rate}, {} times told, first {:?}, some {:?}", samples.len(), told.len(), told.first(), samples.get(1000..1004));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!samples.is_empty() && !told.is_empty());
    }
}
