/// How many memory blocks the game makes of a resource block of `size` bytes.
pub(crate) fn map_blocks(size: usize) -> usize {
    (size >= 0x1_0000) as usize + (size & 0xFFF0 != 0) as usize
}
