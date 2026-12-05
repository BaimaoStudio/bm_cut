use super::*;
use windows::{
    core::{Error, BOOL, HRESULT},
    Win32::{
        Foundation::HGLOBAL,
        System::Com::{
            IAdviseSink, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0,
        },
    },
};

#[implement(IDataObject)]
struct Fixture {
    formats: Vec<(u16, i32, Vec<u8>)>,
}
fn unsupported<T>() -> WinResult<T> {
    Err(Error::from_hresult(HRESULT(0x80004001u32 as i32)))
}
impl IDataObject_Impl for Fixture_Impl {
    fn GetData(&self, format: *const FORMATETC) -> WinResult<STGMEDIUM> {
        unsafe {
            if format.is_null() {
                return unsupported();
            }
            let fmt = &*format;
            let bytes = &self
                .formats
                .iter()
                .find(|(kind, index, _)| *kind == fmt.cfFormat && *index == fmt.lindex)
                .ok_or_else(|| Error::from_hresult(HRESULT(0x80040064u32 as i32)))?
                .2;
            let memory = GlobalAlloc(2, bytes.len());
            let target = GlobalLock(memory);
            if target.is_null() {
                return unsupported();
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len());
            GlobalUnlock(memory);
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 {
                    hGlobal: HGLOBAL(memory as *mut c_void),
                },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            })
        }
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> WinResult<()> {
        unsupported()
    }
    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        unsafe {
            if !format.is_null()
                && self.formats.iter().any(|(kind, index, _)| {
                    *kind == (*format).cfFormat && *index == (*format).lindex
                })
            {
                HRESULT(0)
            } else {
                HRESULT(0x80040064u32 as i32)
            }
        }
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        HRESULT(0x80004001u32 as i32)
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> WinResult<()> {
        unsupported()
    }
    fn EnumFormatEtc(&self, _: u32) -> WinResult<IEnumFORMATETC> {
        unsupported()
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<'_, IAdviseSink>) -> WinResult<u32> {
        unsupported()
    }
    fn DUnadvise(&self, _: u32) -> WinResult<()> {
        unsupported()
    }
    fn EnumDAdvise(&self) -> WinResult<IEnumSTATDATA> {
        unsupported()
    }
}
fn fixture(formats: Vec<(u16, i32, Vec<u8>)>) -> IDataObject {
    Fixture { formats }.into()
}
fn utf16_bytes(value: &str) -> Vec<u8> {
    value.encode_utf16().flat_map(u16::to_le_bytes).collect()
}
#[test]
fn copied_image_files_exclude_other_documents() {
    unsafe {
        let _ = OleInitialize(None);
        let mut bytes = vec![0u8; 20];
        bytes[..4].copy_from_slice(&20u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
        bytes.extend(utf16_bytes("C:\\photo.png\0C:\\notes.pdf\0\0"));
        let object = fixture(vec![(15, -1, bytes)]);
        assert_eq!(object_inputs(&object, true).len(), 1);
        assert_eq!(object_inputs(&object, false).len(), 2);
    }
}
#[test]
fn text_urls_are_not_downloaded_from_clipboard() {
    unsafe {
        let _ = OleInitialize(None);
        let object = fixture(vec![(13, -1, utf16_bytes("https://example.com/a.png\0"))]);
        assert!(matches!(
            object_inputs(&object, true).as_slice(),
            [Input::Text(..)]
        ));
    }
}
#[test]
fn actual_virtual_file_data_object() {
    unsafe {
        let _ = OleInitialize(None);
        let mut descriptor = vec![0u8; 596];
        descriptor[..4].copy_from_slice(&1u32.to_le_bytes());
        let name = utf16_bytes("image.png\0");
        descriptor[76..76 + name.len()].copy_from_slice(&name);
        let mut png = Cursor::new(vec![]);
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let bytes = png.into_inner();
        let object = fixture(vec![
            (format("FileGroupDescriptorW"), -1, descriptor),
            (format("FileContents"), 0, bytes.clone()),
        ]);
        let inputs = object_inputs(&object, false);
        assert!(
            matches!(&inputs[..],[Input::VirtualFile(data,name,_)] if data==&bytes&&name=="image.png")
        );
    }
}
#[test]
fn html_drop_and_private_reference() {
    unsafe {
        let _ = OleInitialize(None);
        let object = fixture(vec![(
            format("HTML Format"),
            -1,
            b"SourceURL:https://example.com/page\r\n<img src='/photo.png'>".to_vec(),
        )]);
        assert!(
            matches!(object_inputs(&object,false).as_slice(),[Input::Url(url,_)] if url=="https://example.com/photo.png")
        );
        let object = fixture(vec![
            (
                format("HTML Format"),
                -1,
                b"<img src='blob:private'>".to_vec(),
            ),
            (13, -1, utf16_bytes("blob:private\0")),
        ]);
        assert!(object_inputs(&object, false).is_empty());
    }
}
