pub fn internet(data: &[u8]) -> u16 {
    let mut s = 0u32;
    let mut c = data.chunks_exact(2);
    for x in &mut c {
        s = s.wrapping_add(u16::from_be_bytes([x[0], x[1]]) as u32)
    }
    if let Some(&x) = c.remainder().first() {
        s = s.wrapping_add((x as u32) << 8)
    }
    while s >> 16 != 0 {
        s = (s & 0xffff) + (s >> 16)
    }
    !(s as u16)
}
