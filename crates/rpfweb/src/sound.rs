pub fn decode_opus(_packets: &[Vec<u8>], _channels: usize) -> anyhow::Result<Vec<i16>> {
    anyhow::bail!("decoding Opus is not part of the web build")
}
