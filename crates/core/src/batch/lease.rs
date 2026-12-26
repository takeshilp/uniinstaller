//! Serialize uninstallers across the user's GUI and CLI, including different stores.
//! No commands or file paths are received from the other process.
use crate::{Error, Result, env::Env};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::PCWSTR;

/// Acquired and released on the same blocking worker. A helper performs the request on
/// behalf of its client, which holds this guard until the answer arrives.
pub struct NativeLease(HANDLE);

pub fn reserve(env: &Env) -> Result<NativeLease> {
    crate::ops::guard(env)?;
    let name = if env.sandbox {
        // Independent test fixtures must not stall each other or the real session.
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        let root = env
            .sandbox_scope
            .as_ref()
            .map_or(&env.data_dir, |(root, _)| root);
        crate::paths::norm(root).hash(&mut h);
        format!(r"Local\Uniinstaller.Sandbox.Native.{:x}", h.finish())
    } else {
        r"Local\Uniinstaller.Native".into()
    };
    let name = crate::wide(name);
    // SAFETY: NUL-terminated name, no borrowed handle escapes. A successful wait transfers
    // ownership to this thread. Failure (including an inaccessible object) never grants a run.
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()))
            .map_err(|_| Error(super::RUNNING.into()))?;
        if matches!(
            WaitForSingleObject(handle, 0),
            WAIT_OBJECT_0 | WAIT_ABANDONED
        ) {
            Ok(NativeLease(handle))
        } else {
            let _ = CloseHandle(handle);
            Err(Error(super::RUNNING.into()))
        }
    }
}

impl Drop for NativeLease {
    fn drop(&mut self) {
        // SAFETY: this worker owns the mutex and the handle until drop.
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}
