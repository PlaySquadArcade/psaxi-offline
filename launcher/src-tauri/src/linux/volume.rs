//! Linux (Steam Deck): no per-app Windows mixer; use the system volume.

pub fn set_now(_percent: u8) -> Result<usize, String> {
    Ok(0)
}

pub fn watch_after_launch(_percent: u8) {}
