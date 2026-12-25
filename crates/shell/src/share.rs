//! The Windows share sheet.

use std::path::Path;
use std::sync::OnceLock;

use windows::ApplicationModel::DataTransfer::{
    DataRequest, DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::{HSTRING, Interface, factory};

use crate::com::{Apartment, Explain, display_name, shell_item, shell_path};

/// Opens the share sheet for the file and returns while it is still open. `owner` must be a visible
/// window of the calling thread.
pub fn share_file(owner: HWND, path: &Path) -> Result<(), String> {
    const FAILURE: &str = "The share window could not be opened";
    let _apartment = Apartment::enter()?;
    shell_item(path)?;
    let file = shell_path(path)?;
    let title = HSTRING::from(display_name(path));

    let interop: IDataTransferManagerInterop =
        factory::<DataTransferManager, _>().explain(FAILURE)?;
    let manager: DataTransferManager = unsafe { interop.GetForWindow(owner) }.explain(FAILURE)?;

    // One manager serves the window for its whole life, so the handler removes itself: otherwise
    // the next share would also run this one.
    let token = std::sync::Arc::new(OnceLock::new());
    let handler_token = token.clone();
    let handler = TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(
        move |manager, arguments| {
            if let (Some(manager), Some(token)) = (manager.as_ref(), handler_token.get()) {
                manager.RemoveDataRequested(*token)?;
            }
            provide(&arguments.ok()?.Request()?, &title, &file)
        },
    );
    let registered = manager.DataRequested(&handler).explain(FAILURE)?;
    let _ = token.set(registered);

    unsafe { interop.ShowShareUIForWindow(owner) }
        .explain(FAILURE)
        .inspect_err(|_| {
            let _ = manager.RemoveDataRequested(registered);
        })
}

fn provide(request: &DataRequest, title: &HSTRING, file: &HSTRING) -> windows::core::Result<()> {
    request.Data()?.Properties()?.SetTitle(title)?;
    let deferral = request.GetDeferral()?;
    let (request, file) = (request.clone(), file.clone());
    // Opening the file can wait on a slow drive, which must not stall the UI thread.
    std::thread::spawn(move || {
        if let Err(error) = add_file(&request, &file) {
            let _ = request.FailWithDisplayText(&HSTRING::from(error.message()));
        }
        let _ = deferral.Complete();
    });
    Ok(())
}

fn add_file(request: &DataRequest, file: &HSTRING) -> windows::core::Result<()> {
    let item: IStorageItem = StorageFile::GetFileFromPathAsync(file)?.join()?.cast()?;
    request
        .Data()?
        .SetStorageItems(&IIterable::from_marshaled(vec![Some(item)])?, true)
}
