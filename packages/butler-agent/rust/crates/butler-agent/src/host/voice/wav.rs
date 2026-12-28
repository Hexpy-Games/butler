const PCM_FORMAT: [u8; 16] = [1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0];

pub(super) fn pcm(wav: &[u8]) -> Option<&[u8]> {
    let size = u32::from_le_bytes(wav.get(4..8)?.try_into().ok()?) as usize;
    if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" || size != wav.len().checked_sub(8)? {
        return None;
    }
    let mut chunks = wav.get(12..)?;
    let mut format = false;
    let mut audio = None;
    while !chunks.is_empty() {
        let tag = chunks.get(..4)?;
        let size = u32::from_le_bytes(chunks.get(4..8)?.try_into().ok()?) as usize;
        let data = chunks.get(8..)?;
        let payload = data.get(..size)?;
        match tag {
            b"fmt " => {
                if format
                    || !payload
                        .strip_prefix(&PCM_FORMAT)
                        .is_some_and(|extension| matches!(extension, [] | [0, 0]))
                {
                    return None;
                }
                format = true;
            }
            b"data" => {
                if !format || audio.is_some() || !size.is_multiple_of(2) {
                    return None;
                }
                audio = Some(payload);
            }
            _ => {}
        }
        chunks = data.get(size.checked_add(size % 2)?..)?;
    }
    audio
}

pub(super) fn speech(pcm: &[u8]) -> bool {
    // A -50 dBFS RMS corresponds to a mean square of 32768² × 10⁻⁵.
    const THRESHOLD: f64 = 32768.0 * 32768.0 * 0.00001;
    pcm.chunks(3200).any(|window| {
        let (samples, _) = window.as_chunks::<2>();
        let energy: i64 = samples
            .iter()
            .map(|sample| {
                let value = i64::from(i16::from_le_bytes(*sample));
                value * value
            })
            .sum();
        energy as f64 >= THRESHOLD * (window.len() / 2) as f64
    })
}
