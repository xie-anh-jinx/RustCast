//! AutoDJ playlist scheduler and playout queue for RustCast.

use rustcast_core::Track;
use std::collections::VecDeque;

/// Simple FIFO AutoDJ queue placeholder.
#[derive(Debug, Default)]
pub struct AutoDjQueue {
    tracks: VecDeque<Track>,
}

impl AutoDjQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, track: Track) {
        self.tracks.push_back(track);
    }

    pub fn next_track(&mut self) -> Option<Track> {
        self.tracks.pop_front()
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_returns_tracks_in_order() {
        let mut queue = AutoDjQueue::new();
        queue.enqueue(Track {
            id: 1,
            title: "First".into(),
            artist: "Artist A".into(),
            album: None,
            file_path: "first.mp3".into(),
            duration_secs: 180,
        });
        queue.enqueue(Track {
            id: 2,
            title: "Second".into(),
            artist: "Artist B".into(),
            album: None,
            file_path: "second.mp3".into(),
            duration_secs: 200,
        });

        assert_eq!(queue.len(), 2);
        assert_eq!(queue.next_track().unwrap().id, 1);
        assert_eq!(queue.next_track().unwrap().id, 2);
        assert!(queue.is_empty());
    }
}
