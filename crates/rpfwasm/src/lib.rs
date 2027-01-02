//! How a program in WebAssembly and its page give data to each other. The other side is `src/lib/wasm.ts`.
use anyhow::Result;
use serde_json::Value;
use std::cell::RefCell;

thread_local! {
    /// What the last call gives to the page.
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Keeps the result or the error for the page. The page gets 0, or 1 for an error.
pub fn finish(result: Result<Vec<u8>>) -> u32 {
    let (out, code) = match result {
        Ok(out) => (out, 0),
        Err(why) => (format!("{why:#}").into_bytes(), 1),
    };
    OUT.set(out);
    code
}

pub fn finish_json(result: Result<Value>) -> u32 {
    finish(result.and_then(|v| Ok(serde_json::to_vec(&v)?)))
}

/// What the page gave.
///
/// # Safety
/// `p` must point to `len` readable bytes.
pub unsafe fn slice<'a>(p: *const u8, len: u32) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    std::slice::from_raw_parts(p, len as usize)
}

#[no_mangle]
pub extern "C" fn alloc(len: u32) -> *mut u8 {
    let mut v = vec![0u8; len.max(1) as usize];
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `p` must come from `alloc(len)`.
#[no_mangle]
pub unsafe extern "C" fn dealloc(p: *mut u8, len: u32) {
    drop(Vec::from_raw_parts(p, len.max(1) as usize, len.max(1) as usize));
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    OUT.with_borrow(Vec::as_ptr)
}

#[no_mangle]
pub extern "C" fn out_len() -> u32 {
    OUT.with_borrow(|o| o.len() as u32)
}

#[no_mangle]
pub extern "C" fn out_free() {
    OUT.take();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_gets_the_result_or_the_error() {
        assert_eq!(finish(Ok(vec![1, 2])), 0);
        assert_eq!(unsafe { slice(out_ptr(), out_len()) }, [1, 2]);
        assert_eq!(finish_json(Err(anyhow::anyhow!("no"))), 1);
        assert_eq!(unsafe { slice(out_ptr(), out_len()) }, b"no");
        out_free();
        assert_eq!(out_len(), 0);
    }
}
