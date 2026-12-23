//! Audio metadata extraction (via `lofty`) and media directory scanner.

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::prelude::Accessor;
use std::path::{Path, PathBuf};

const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "opus", "m4a", "aac", "wav"];

/// Metadata extracted from a local audio file.
#[derive(Debug, Clone)]
pub struct ScannedTrack {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub file_path: String,
    pub duration_secs: u64,
}

/// Checks whether a path has a supported audio file extension.
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Extracts audio metadata using `lofty`, falling back to filename parsing if tags are absent.
pub fn extract_metadata(path: &Path) -> ScannedTrack {
    let fallback_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track");

    let (fallback_artist, fallback_title) = match fallback_stem.split_once(" - ") {
        Some((artist, title)) => (artist.trim().to_string(), title.trim().to_string()),
        None => ("Unknown Artist".to_string(), fallback_stem.trim().to_string()),
    };

    let mut title = fallback_title;
    let mut artist = fallback_artist;
    let mut album = None;
    let mut duration_secs = 0;

    if let Ok(tagged_file) = lofty::read_from_path(path) {
        duration_secs = tagged_file.properties().duration().as_secs();
        if let Some(tag) = tagged_file
            .primary_tag()
            .or_else(|| tagged_file.first_tag())
        {
            if let Some(t) = tag.title().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
                title = t;
            }
            if let Some(a) = tag.artist().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
                artist = a;
            }
            album = tag
                .album()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
        }
    }

    ScannedTrack {
        title,
        artist,
        album,
        file_path: path.to_string_lossy().to_string(),
        duration_secs,
    }
}

/// Extracts the first embedded cover art image `(mime_type, bytes)` from an audio file using `lofty`.
pub fn extract_album_art(path: &Path) -> Option<(String, Vec<u8>)> {
    let tagged_file = lofty::read_from_path(path).ok()?;
    let tag = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())?;
    let pic = tag.pictures().first()?;
    let mime = pic
        .mime_type()
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| "image/jpeg".to_string());
    Some((mime, pic.data().to_vec()))
}

/// Default SVG cover art placeholder when a track has no embedded picture.
pub const DEFAULT_COVER_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#f97316"/>
      <stop offset="100%" stop-color="#0f172a"/>
    </linearGradient>
  </defs>
  <rect width="240" height="240" rx="24" fill="url(#g)"/>
  <circle cx="120" cy="120" r="62" fill="none" stroke="#f8fafc" stroke-width="6" opacity="0.85"/>
  <circle cx="120" cy="120" r="18" fill="#f8fafc"/>
</svg>"##;

/// Recursively scans `dir` for supported audio files and extracts their metadata.
pub fn scan_directory(dir: &Path) -> std::io::Result<Vec<ScannedTrack>> {
    let mut files = Vec::new();
    collect_audio_files(dir, &mut files)?;
    files.sort();
    Ok(files.iter().map(|p| extract_metadata(p)).collect())
}

fn collect_audio_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_audio_files(&path, out)?;
        } else if is_audio_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// Sanitizes an uploaded filename to prevent path traversal.
pub fn sanitize_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload.mp3");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "upload.mp3".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_artist_and_title_fallback_from_filename() {
        let meta = extract_metadata(Path::new("/tmp/nonexistent/Daft Punk - One More Time.mp3"));
        assert_eq!(meta.artist, "Daft Punk");
        assert_eq!(meta.title, "One More Time");
        assert_eq!(meta.duration_secs, 0);
    }

    #[test]
    fn sanitizes_traversal_filenames() {
        assert_eq!(sanitize_filename("../../etc/passwd.mp3"), "passwd.mp3");
        assert_eq!(sanitize_filename("Artist - Track (Live).mp3"), "Artist - Track _Live_.mp3");
    }
}
