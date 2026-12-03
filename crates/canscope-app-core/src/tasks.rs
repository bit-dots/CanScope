use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

use canscope_parser::{AscReader, ParseError};

pub enum IndexTaskMessage {
    Progress { indexed_frames: u64 },
    Complete(Box<Result<AscReader, ParseError>>),
}

pub fn start_asc_index_task(
    path: PathBuf,
    cache_dir: PathBuf,
) -> (Receiver<IndexTaskMessage>, JoinHandle<()>) {
    let (sender, receiver) = mpsc::channel();
    let thread = thread::spawn(move || {
        let progress_sender = sender.clone();
        let result =
            AscReader::open_with_cache_and_progress(path, cache_dir, move |indexed_frames| {
                let _ = progress_sender.send(IndexTaskMessage::Progress { indexed_frames });
                Ok(())
            });
        let _ = sender.send(IndexTaskMessage::Complete(Box::new(result)));
    });
    (receiver, thread)
}
