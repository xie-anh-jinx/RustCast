use rustcast_core::Station;

fn main() {
    let default_station = Station {
        id: 1,
        name: "RustCast Radio".to_string(),
        shortcode: "rustcast".to_string(),
        description: "Lightweight web radio powered by Rust".to_string(),
        mount_path: "/radio.mp3".to_string(),
        bitrate_kbps: 128,
    };

    println!(
        "RustCast v{} initialized — default station: {} ({} @ {} kbps)",
        env!("CARGO_PKG_VERSION"),
        default_station.name,
        default_station.mount_path,
        default_station.bitrate_kbps
    );
}
