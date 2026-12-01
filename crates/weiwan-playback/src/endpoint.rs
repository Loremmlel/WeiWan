use std::sync::mpsc::Sender;

use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::*,
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
    },
    core::{PCWSTR, Result, implement},
};

use crate::player::Command;

#[implement(IMMNotificationClient)]
struct Listener(Sender<Command>);

#[allow(non_snake_case)]
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            let _ = self.0.send(Command::DefaultChanged);
        }
        Ok(())
    }
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> Result<()> {
        if state != DEVICE_STATE_ACTIVE && !id.is_null() {
            let _ = self
                .0
                .send(Command::Disconnected(unsafe { id.to_string()? }));
        }
        Ok(())
    }
    fn OnDeviceRemoved(&self, id: &PCWSTR) -> Result<()> {
        if !id.is_null() {
            let _ = self
                .0
                .send(Command::Disconnected(unsafe { id.to_string()? }));
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub(crate) struct Monitor {
    enumerator: IMMDeviceEnumerator,
    listener: IMMNotificationClient,
    _apartment: Apartment,
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

impl Monitor {
    pub fn new(sender: Sender<Command>) -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let apartment = Apartment;
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let listener: IMMNotificationClient = Listener(sender).into();
        unsafe {
            enumerator.RegisterEndpointNotificationCallback(&listener)?;
        }
        Ok(Self {
            enumerator,
            listener,
            _apartment: apartment,
        })
    }

    pub fn default_id(&self) -> Result<String> {
        unsafe {
            let device = self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = device.GetId()?;
            let result = id.to_string();
            CoTaskMemFree(Some(id.0.cast()));
            Ok(result?)
        }
    }

    pub fn active(&self, id: &str) -> bool {
        let id: Vec<_> = id.encode_utf16().chain(Some(0)).collect();
        unsafe {
            self.enumerator
                .GetDevice(PCWSTR(id.as_ptr()))
                .and_then(|device| device.GetState())
                == Ok(DEVICE_STATE_ACTIVE)
        }
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.listener);
        }
    }
}
