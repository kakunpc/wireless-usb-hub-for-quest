use std::ffi::c_void;
use std::io::{self, ErrorKind};
use std::ptr::NonNull;

pub const BLOCK: usize = 16384;
pub const HEADER: usize = 24;
pub const RECORD: usize = BLOCK + HEADER;

extern "C" {
    fn q_new(method: i32, sender: i32) -> *mut c_void;
    fn q_free(c: *mut c_void);
    fn q_body(c: *mut c_void, p: *const u8) -> usize;
    fn q_encode(c: *mut c_void, p: *const u8, n: usize, out: *mut u8) -> usize;
    fn q_decode(c: *mut c_void, p: *const u8, n: usize, out: *mut u8) -> usize;
}

// A single-direction context never crosses threads. Fixed array sizes enforce
// the C buffer contract. Record lengths come only from the checked header.
pub struct Codec(NonNull<c_void>);

fn checked(n: usize) -> io::Result<usize> {
    if n == 0 {
        Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid tunnel record or codec error",
        ))
    } else {
        Ok(n)
    }
}

impl Codec {
    pub fn new(method: i32, sender: bool) -> io::Result<Self> {
        NonNull::new(unsafe { q_new(method, sender.into()) })
            .map(Self)
            .ok_or_else(|| io::Error::other("codec initialization failed"))
    }
    pub fn body(&self, wire: &[u8; RECORD]) -> io::Result<usize> {
        checked(unsafe { q_body(self.0.as_ptr(), wire.as_ptr()) })
    }
    pub fn encode(&mut self, data: &[u8], wire: &mut [u8; RECORD]) -> io::Result<usize> {
        checked(unsafe {
            q_encode(
                self.0.as_ptr(),
                data.as_ptr(),
                data.len(),
                wire.as_mut_ptr(),
            )
        })
    }
    pub fn decode(&mut self, wire: &[u8], out: &mut [u8; BLOCK]) -> io::Result<usize> {
        checked(unsafe { q_decode(self.0.as_ptr(), wire.as_ptr(), wire.len(), out.as_mut_ptr()) })
    }
}
impl Drop for Codec {
    fn drop(&mut self) {
        unsafe { q_free(self.0.as_ptr()) }
    }
}
pub mod transport;
