//! A stream that collects an encoder's output in memory. The one Windows offers grows in tiny steps, which
//! makes writing a large TIFF take ten times as long.

use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::{E_NOTIMPL, S_OK, STG_E_INVALIDFUNCTION};
use windows::Win32::System::Com::*;
use windows::core::{HRESULT, Ref, Result, implement};

#[derive(Default)]
struct Content {
    data: Vec<u8>,
    position: usize,
}

/// Gives access to what was written to the stream made from it.
#[derive(Clone, Default)]
pub struct Memory(Arc<Mutex<Content>>);

impl Memory {
    pub fn stream(&self) -> IStream {
        Stream(self.clone()).into()
    }

    pub fn take(self) -> Vec<u8> {
        std::mem::take(&mut self.content().data)
    }

    fn content(&self) -> MutexGuard<'_, Content> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[implement(IStream)]
struct Stream(Memory);

impl ISequentialStream_Impl for Stream_Impl {
    fn Read(&self, to: *mut c_void, length: u32, read: *mut u32) -> HRESULT {
        let mut content = self.0.content();
        let from = content.position.min(content.data.len());
        let count = (length as usize).min(content.data.len() - from);
        // SAFETY: the caller provides `length` writable bytes and, if anything, a valid counter.
        unsafe {
            std::ptr::copy_nonoverlapping(content.data[from..].as_ptr(), to.cast(), count);
            if !read.is_null() {
                *read = count as u32;
            }
        }
        content.position = from + count;
        S_OK
    }

    fn Write(&self, from: *const c_void, length: u32, written: *mut u32) -> HRESULT {
        let mut content = self.0.content();
        let Content { data, position } = &mut *content;
        let end = *position + length as usize;
        if data.len() < end {
            data.resize(end, 0);
        }
        // SAFETY: the caller provides `length` readable bytes and, if anything, a valid counter.
        unsafe {
            std::ptr::copy_nonoverlapping(from.cast(), data[*position..end].as_mut_ptr(), length as usize);
            if !written.is_null() {
                *written = length;
            }
        }
        *position = end;
        S_OK
    }
}

impl IStream_Impl for Stream_Impl {
    fn Seek(&self, distance: i64, origin: STREAM_SEEK, position: *mut u64) -> Result<()> {
        let mut content = self.0.content();
        let base = match origin {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => content.position,
            _ => content.data.len(),
        };
        let target = usize::try_from(base as i64 + distance).map_err(|_| STG_E_INVALIDFUNCTION)?;
        content.position = target;
        if !position.is_null() {
            // SAFETY: a non-null pointer from the caller is valid.
            unsafe { *position = target as u64 };
        }
        Ok(())
    }

    fn SetSize(&self, size: u64) -> Result<()> {
        self.0.content().data.resize(size as usize, 0);
        Ok(())
    }

    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }

    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, status: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        let size = self.0.content().data.len() as u64;
        // SAFETY: the caller provides the structure to fill.
        unsafe { *status = STATSTG { r#type: STGTY_STREAM.0 as _, cbSize: size, ..Default::default() } };
        Ok(())
    }

    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}
