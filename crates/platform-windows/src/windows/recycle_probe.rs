//! Explorer's recycle operation. The transfer flags on the particular
//! source item decide whether a permanent action needs explicit approval.

use super::{ComApartment, OwnerWindow};
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows_api::Win32::{
    Foundation::{E_ABORT, HWND},
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Shell::{
        FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_ADDUNDORECORD, FOFX_EARLYFAILURE,
        FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink,
        IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
        TSF_DELETE_RECYCLE_IF_POSSIBLE,
    },
};
use windows_core::{HRESULT, PCWSTR, Ref, implement};

#[implement(IFileOperationProgressSink, Agile = false)]
struct Recycle;

impl IFileOperationProgressSink_Impl for Recycle_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows_core::Result<()> {
        eprintln!(
            "recycle probe pre {flags:x} recyclable={}",
            flags & (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32) != 0
        );
        if flags & (TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32) != 0 {
            Ok(())
        } else {
            Err(E_ABORT.into())
        }
    }
    fn PostDeleteItem(
        &self,
        flags: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        item: Ref<IShellItem>,
    ) -> windows_core::Result<()> {
        eprintln!(
            "recycle probe post {flags:x} result={result:?} item={}",
            !item.is_null()
        );
        Ok(())
    }
    fn FinishOperations(&self, result: HRESULT) -> windows_core::Result<()> {
        eprintln!("recycle probe finish {result:?}");
        Ok(())
    }
    fn StartOperations(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> windows_core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows_core::Result<()> {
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
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows_core::Result<()> {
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
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> {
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
    ) -> windows_core::Result<()> {
        Ok(())
    }
}

fn run(path: &Path, owner: Option<OwnerWindow>) -> windows_core::Result<bool> {
    let file: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let sink: IFileOperationProgressSink = Recycle.into();
    // SAFETY: COM is initialized on the calling thread. All interfaces
    // stay alive through PerformOperations and the path is terminated.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        if let Some(owner) = owner {
            op.SetOwnerWindow(HWND(owner as _))?;
        }
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(file.as_ptr()), None)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE
                | FOFX_ADDUNDORECORD
                | FOFX_EARLYFAILURE
                | FOF_NOERRORUI
                | FOF_SILENT
                | FOF_NOCONFIRMATION,
        )?;
        op.DeleteItem(&item, &sink)?;
        op.PerformOperations()?;
        Ok(!op.GetAnyOperationsAborted()?.as_bool())
    }
}

#[test]
#[ignore]
fn probe_recycle_flags() {
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").unwrap(),
        "github-hosted"
    );
    let _com = ComApartment::enter().unwrap();
    let dir = std::env::var_os("ARCFORGE_RECYCLE_FIXTURE").unwrap();
    let dir = Path::new(&dir);
    assert_eq!(dir.file_name().unwrap(), "Review");
    assert_eq!(dir.components().count(), 3);
    for size in [123, 40 * 1024 * 1024] {
        let path = dir.join(format!("created-by-this-test-{size}.zip"));
        std::fs::File::create_new(&path)
            .unwrap()
            .set_len(size)
            .unwrap();
        let result = run(&path, None);
        eprintln!(
            "recycle probe size={size} result={result:?} exists={}",
            path.exists()
        );
        if size > 123 {
            assert!(path.exists(), "Shell did not retain the oversized fixture");
        } else {
            assert!(!path.exists());
        }
    }
}
