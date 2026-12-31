use super::*;
use crate::services::with_runtime;
use windows::{
    Devices::{
        Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice},
        Enumeration::DeviceInformation,
    },
    Win32::{
        Foundation::FILETIME,
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK},
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    },
    core::HSTRING,
};

pub(super) fn bluetooth() -> Result<Vec<(String, Option<u8>)>> {
    with_runtime(|| {
        let connected = BluetoothConnectionStatus::Connected;
        let mut devices = Vec::new();
        let mut available = false;
        for filter in [
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected),
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected),
        ] {
            let Ok(list) =
                filter.and_then(|query| DeviceInformation::FindAllAsyncAqsFilter(&query)?.get())
            else {
                continue;
            };
            available = true;
            for i in 0..list.Size()? {
                let name = list.GetAt(i)?.Name()?.to_string_lossy();
                if !name.is_empty() {
                    devices.push((name, None));
                }
            }
        }
        ensure!(available, "无法读取蓝牙设备，请检查系统权限");
        devices.sort();
        devices.dedup();
        Ok(devices)
    })
}

pub(super) fn volume(level: Option<&str>) -> Result<(u32, bool)> {
    with_runtime(|| unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let audio: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        match level {
            Some("toggle") => audio.SetMute(!audio.GetMute()?.as_bool(), std::ptr::null())?,
            Some(value) => {
                let percent = value
                    .strip_suffix('%')
                    .context("无效音量")?
                    .parse::<u32>()?;
                audio
                    .SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100., std::ptr::null())?;
            }
            None => {}
        }
        Ok((
            (audio.GetMasterVolumeLevelScalar()? * 100.).round() as u32,
            audio.GetMute()?.as_bool(),
        ))
    })
}

impl Sample {
    pub(super) fn read() -> Result<Self> {
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let root = HSTRING::from(format!(
            "{}\\",
            std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
        ));
        let (mut total, mut free) = (0, 0);
        let (mut rx, mut tx) = (0, 0);
        unsafe {
            GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user))?;
            GlobalMemoryStatusEx(&mut memory)?;
            GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free))?;
            let mut table = std::ptr::null_mut();
            GetIfTable2(&mut table).ok()?;
            // The table ends in NumEntries contiguous MIB_IF_ROW2 values.
            let interfaces =
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for row in interfaces
                .iter()
                .filter(|row| row.Type != IF_TYPE_SOFTWARE_LOOPBACK)
            {
                rx += row.InOctets;
                tx += row.OutOctets;
            }
            FreeMibTable(table.cast());
        }
        Ok(Self {
            at: Instant::now(),
            total: ticks(kernel) + ticks(user),
            idle: ticks(idle),
            memory: 1. - memory.ullAvailPhys as f64 / memory.ullTotalPhys.max(1) as f64,
            disk: 1. - free as f64 / total.max(1) as f64,
            rx,
            tx,
        })
    }
}
