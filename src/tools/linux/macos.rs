use super::*;
use std::{process::Command, ptr, sync::OnceLock};

pub(super) fn bluetooth() -> Result<Vec<(String, Option<u8>)>> {
    let out = Command::new("/usr/sbin/system_profiler")
        .args(["SPBluetoothDataType", "-json"])
        .output()?;
    ensure!(out.status.success(), "无法读取蓝牙设备");
    let data: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut devices = Vec::new();
    if let Some(items) = data["SPBluetoothDataType"][0]["device_connected"].as_array() {
        for device in items {
            if let Some(fields) = device.as_object() {
                for (name, props) in fields {
                    let battery = props["device_batteryLevelMain"]
                        .as_str()
                        .and_then(|v| v.trim_end_matches('%').trim().parse::<u8>().ok())
                        .filter(|n| *n <= 100);
                    devices.push((name.clone(), battery));
                }
            }
        }
    }
    Ok(devices)
}

pub(super) fn volume(level: Option<&str>) -> Result<(u32, bool)> {
    let action = match level {
        Some("toggle") => {
            "set volume output muted (not (output muted of (get volume settings)))".to_owned()
        }
        Some(value) => {
            let percent = value
                .strip_suffix('%')
                .context("无效音量")?
                .parse::<u32>()?;
            format!("set volume output volume {}", percent.min(100))
        }
        None => String::new(),
    };
    let script = format!(
        "{action}\nset v to get volume settings\nreturn {{output volume of v, output muted of v}}"
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()?;
    ensure!(output.status.success(), "当前设备无法控制音量");
    let reply = String::from_utf8(output.stdout)?;
    let (volume, mute) = reply.trim().split_once(',').context("无法读取音量")?;
    Ok((volume.parse()?, mute.trim().parse()?))
}

fn network() -> Result<(u64, u64)> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut size = 0;
    let mut bytes;
    unsafe {
        ensure!(
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                ptr::null_mut(),
                &mut size,
                ptr::null_mut(),
                0
            ) == 0,
            "网卡计数不可用"
        );
        bytes = vec![0u8; size];
        ensure!(
            libc::sysctl(
                mib.as_mut_ptr(),
                6,
                bytes.as_mut_ptr().cast(),
                &mut size,
                ptr::null_mut(),
                0
            ) == 0,
            "网卡计数不可用"
        );
    }
    let mut data = &bytes[..size];
    let (mut rx, mut tx) = (0, 0);
    while data.len() >= 4 {
        let len = u16::from_ne_bytes([data[0], data[1]]) as usize;
        ensure!((4..=data.len()).contains(&len), "网卡计数不完整");
        if data[3] == libc::RTM_IFINFO2 as u8 && len >= size_of::<libc::if_msghdr2>() {
            // Routing messages are variable-sized and not necessarily word-aligned.
            let item = unsafe { data.as_ptr().cast::<libc::if_msghdr2>().read_unaligned() };
            if item.ifm_flags & libc::IFF_LOOPBACK == 0 {
                rx += item.ifm_data.ifi_ibytes;
                tx += item.ifm_data.ifi_obytes;
            }
        }
        data = &data[len..];
    }
    Ok((rx, tx))
}

impl Sample {
    pub(super) fn read() -> Result<Self> {
        // Reuse one host port across samples, rather than acquiring a new send right per tick.
        static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
        // libc recommends mach2 for this binding. Keep the existing libc ABI
        // alongside the host_statistics calls until migrating them together.
        #[allow(deprecated)]
        let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
        let mut cpu = [0i32; 4];
        let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
        let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        let mut vm_count = libc::HOST_VM_INFO64_COUNT;
        let mut disk: libc::statfs = unsafe { std::mem::zeroed() };
        unsafe {
            ensure!(
                libc::host_statistics(host, libc::HOST_CPU_LOAD_INFO, cpu.as_mut_ptr(), &mut count)
                    == 0,
                "无法读取 CPU"
            );
            ensure!(
                libc::host_statistics64(
                    host,
                    libc::HOST_VM_INFO64,
                    ptr::addr_of_mut!(vm).cast(),
                    &mut vm_count
                ) == 0,
                "无法读取内存"
            );
            ensure!(
                libc::statfs(c"/".as_ptr(), &mut disk) == 0,
                "无法读取系统盘"
            );
        }
        let busy = vm.active_count as f64 + vm.wire_count as f64 + vm.compressor_page_count as f64;
        let available = vm.inactive_count as f64 + vm.free_count as f64;
        let (rx, tx) = network()?;
        Ok(Self {
            at: Instant::now(),
            total: cpu.iter().map(|&v| v as u32 as u64).sum(),
            idle: cpu[libc::CPU_STATE_IDLE as usize] as u32 as u64,
            memory: busy / (busy + available).max(1.),
            disk: 1. - disk.f_bavail as f64 / disk.f_blocks.max(1) as f64,
            rx,
            tx,
        })
    }
}
