pub fn wave(frames: u32, album: &str) -> Vec<u8> {
    let mut v = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    v.extend(8000u32.to_le_bytes());
    v.extend(16000u32.to_le_bytes());
    v.extend([2, 0, 16, 0]);
    let mut name = album.as_bytes().to_vec();
    name.push(0);
    let raw_len = name.len() as u32;
    if name.len() % 2 == 1 {
        name.push(0);
    }
    v.extend(b"LIST");
    v.extend((12 + name.len() as u32).to_le_bytes());
    v.extend(b"INFOIPRD");
    v.extend(raw_len.to_le_bytes());
    v.extend(name);
    v.extend(b"data");
    v.extend((frames * 2).to_le_bytes());
    v.resize(v.len() + frames as usize * 2, 0);
    let length = (v.len() - 8) as u32;
    v[4..8].copy_from_slice(&length.to_le_bytes());
    v
}
