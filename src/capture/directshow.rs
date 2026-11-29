use windows::{
    core::{w, Interface},
    Win32::{
        Foundation::S_OK,
        Media::{
            DirectShow::{IAMCameraControl, IAMVideoProcAmp, IBaseFilter, ICreateDevEnum},
            MediaFoundation::{CLSID_SystemDeviceEnum, CLSID_VideoInputDeviceCategory},
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                StructuredStorage::IPropertyBag, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
            },
            Variant::{VariantClear, VariantToStringAlloc, VARIANT},
        },
    },
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // This instance is created only after a successful COM initialization.
        unsafe {
            CoUninitialize();
        }
    }
}

pub fn inspect(probe: bool) -> Result<Vec<String>, String> {
    (|| -> windows::core::Result<_> {
        // Objects and driver calls stay on this thread. The property bag owns its COM
        // references, while the VARIANT and allocated string are explicitly released here.
        unsafe {
            CoInitializeEx(None,COINIT_MULTITHREADED).ok()?;
            let _apartment = Apartment;
            let instance: ICreateDevEnum = CoCreateInstance(&CLSID_SystemDeviceEnum,None,CLSCTX_INPROC_SERVER)?;
            let mut enumeration = None;
            instance.CreateClassEnumerator(&CLSID_VideoInputDeviceCategory,&mut enumeration,0)?;
            let mut devices = Vec::new();
            let Some(enumeration) = enumeration else { return Ok(devices); };
            loop {
                let mut slot = [None];
                let status = enumeration.Next(&mut slot,None);
                status.ok()?;
                if status != S_OK { break; }
                let Some(moniker) = slot[0].take() else { break; };
                let name = (|| -> windows::core::Result<String> {
                    let bag: IPropertyBag = moniker.BindToStorage(None,None)?;
                    let mut value = VARIANT::default();
                    let string = bag.Read(w!("FriendlyName"),&mut value,None)
                        .and_then(|()| VariantToStringAlloc(&value));
                    let _ = VariantClear(&mut value);
                    let raw = string?;
                    let result = raw.to_string();
                    CoTaskMemFree(Some(raw.0.cast()));
                    Ok(result?)
                })().unwrap_or_else(|error|format!("Nom indisponible · {error}"));
                if probe {
                    let result = moniker.BindToObject::<_,_,IBaseFilter>(None,None);
                    let status = match result {
                        Ok(filter) => {
                            let exposure = if filter.cast::<IAMCameraControl>().is_ok() { "exposée" } else { "absente" };
                            let image = if filter.cast::<IAMVideoProcAmp>().is_ok() { "exposée" } else { "absente" };
                            format!("filtre instancié · interface caméra {exposure} · interface image {image}")
                        }
                        Err(error) => format!("échec d’instanciation · {error}"),
                    };
                    devices.push(format!("{name} · {status}"));
                } else { devices.push(name); }
            }
            Ok(devices)
        }
    })().map_err(|error|format!("DirectShow · {error}"))
}
