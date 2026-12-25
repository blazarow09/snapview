//! Deleting to the Recycle Bin.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::{
    COPYENGINE_S_USER_IGNORED, FOF_ALLOWUNDO, FOF_WANTNUKEWARNING, FOFX_ADDUNDORECORD,
    FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink,
    IFileOperationProgressSink_Impl, IShellItem,
};
use windows::core::{HRESULT, PCWSTR, Ref, implement};

use crate::com::{Apartment, Explain, display_name, shell_item};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteOutcome {
    Recycled,
    /// There was no Recycle Bin for the file and the user agreed to delete it for good.
    DeletedPermanently,
    /// The user cancelled or skipped the file, which is still there.
    Cancelled,
}

/// Moves the file to the Recycle Bin without asking. Where that is impossible (network folders,
/// some removable drives, a file larger than the bin), Windows asks before deleting it permanently.
pub fn delete_file(owner: HWND, path: &Path) -> Result<DeleteOutcome, String> {
    let _apartment = Apartment::enter()?;
    let failure = format!("“{}” could not be deleted", display_name(path));
    let item = shell_item(path)?;
    let outcome = Arc::new(OnceLock::new());
    let sink: IFileOperationProgressSink = Sink {
        outcome: outcome.clone(),
    }
    .into();

    let performed = unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).explain(&failure)?;
        operation.SetOwnerWindow(owner).explain(&failure)?;
        // FOF_NOCONFIRMATION must stay out: with it, Windows deletes a file on a network share for
        // good without a word, even though FOF_WANTNUKEWARNING is set.
        operation
            .SetOperationFlags(
                FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING,
            )
            .explain(&failure)?;
        operation.DeleteItem(&item, &sink).explain(&failure)?;
        let performed = operation.PerformOperations();
        if outcome.get().is_none()
            && operation
                .GetAnyOperationsAborted()
                .is_ok_and(|aborted| aborted.as_bool())
        {
            return Ok(DeleteOutcome::Cancelled);
        }
        performed
    };
    performed.explain(&failure)?;
    outcome.get().copied().ok_or_else(|| format!("{failure}."))
}

#[implement(IFileOperationProgressSink)]
struct Sink {
    outcome: Arc<OnceLock<DeleteOutcome>>,
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        recycled: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        if result == COPYENGINE_S_USER_IGNORED {
            let _ = self.outcome.set(DeleteOutcome::Cancelled);
        } else if result.is_ok() {
            let _ = self.outcome.set(if recycled.is_some() {
                DeleteOutcome::Recycled
            } else {
                DeleteOutcome::DeletedPermanently
            });
        }
        Ok(())
    }

    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}
