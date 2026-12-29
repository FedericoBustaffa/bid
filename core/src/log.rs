//! Files that hold one JSON record per line and only grow.

use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub fn append<T: Serialize>(path: &Path, records: impl IntoIterator<Item = T>) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("logs have a folder"))?;
    let mut file = OpenOptions::new().create(true).append(true).read(true).open(path)?;
    let mut lines = Vec::new();
    if ends_mid_line(&mut file)? {
        lines.push(b'\n'); // a crash cut the last record: keep it from spoiling this one
    }
    for record in records {
        serde_json::to_writer(&mut lines, &record)?;
        lines.push(b'\n');
    }
    file.write_all(&lines)?;
    file.sync_data()
}

/// Every record in the folder's `.jsonl` files. Damaged ones are skipped.
pub fn read_folder<T: DeserializeOwned>(dir: &Path) -> io::Result<Vec<T>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().map_or(true, |e| e != "jsonl") {
            continue;
        }
        for line in fs::read(&path)?.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            match serde_json::from_slice(line) {
                Ok(record) => out.push(record),
                Err(e) => eprintln!("skipping a damaged record in {}: {e}", path.display()),
            }
        }
    }
    Ok(out)
}

fn ends_mid_line(file: &mut File) -> io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last[0] != b'\n')
}
