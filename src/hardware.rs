use serde_json::{Value, json};
use std::{
    collections::HashMap,
    mem::size_of,
    ptr, slice,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::FILETIME,
        NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK},
        System::{
            Performance::*,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    },
    core::w,
};

// Dropping the senders wakes both samplers, including during their sampling intervals.
pub struct Monitor {
    pub events: Receiver<Value>,
    _stop: [Sender<()>; 2],
}

impl Monitor {
    pub fn start() -> Self {
        let (tx, events) = mpsc::channel();
        let (stop_basic, basic) = mpsc::channel();
        let (stop_gpu, gpu) = mpsc::channel();
        let gpu_events = tx.clone();
        thread::spawn(move || sample_basic(tx, basic));
        thread::spawn(move || sample_gpu(gpu_events, gpu));
        Self {
            events,
            _stop: [stop_basic, stop_gpu],
        }
    }
}

const FIRST_INTERVAL: Duration = Duration::from_millis(200);
const INTERVAL: Duration = Duration::from_secs(2);

fn manufacturer() -> Option<String> {
    let mut buf = [0u16; 256];
    let mut bytes = size_of_val(&buf) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\BIOS"),
            w!("SystemManufacturer"),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (result == 0).then(|| {
        String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
    })
}

fn instant_stats() -> Value {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let memory = (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem.dwMemoryLoad);
    let mut power = SYSTEM_POWER_STATUS::default();
    let battery = if unsafe { GetSystemPowerStatus(&mut power) } == 0 {
        None
    } else {
        match (power.BatteryFlag, power.ACLineStatus) {
            (128, _) => Some("NotPresent"),
            (flags, _) if flags != 255 && flags & 8 != 0 => Some("Charging"),
            (_, 0) => Some("Discharging"),
            (_, 1) => Some("Idle"),
            _ => None,
        }
    };
    json!({"memory":memory,"battery":battery,"percent":(power.BatteryLifePercent <= 100).then_some(power.BatteryLifePercent)})
}

fn cpu_times() -> Option<(u64, u64)> {
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    let (mut idle, mut kernel, mut user) = Default::default();
    (unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0)
        .then(|| (ticks(idle), ticks(kernel) + ticks(user)))
}

fn interfaces() -> Option<HashMap<u64, (u64, u64)>> {
    let mut table = ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table) != 0 {
            return None;
        }
        let rows = slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let bytes = rows
            .iter()
            .filter(|r| r.Type != IF_TYPE_SOFTWARE_LOOPBACK)
            .map(|r| (r.InterfaceLuid.Value, (r.InOctets, r.OutOctets)))
            .collect();
        FreeMibTable(table.cast());
        Some(bytes)
    }
}

fn sample_basic(tx: Sender<Value>, stop: Receiver<()>) {
    let mut first = instant_stats();
    first["brand"] = manufacturer().into();
    first["user"] = std::env::var("USERNAME").ok().into();
    if tx.send(first).is_err() {
        return;
    }
    let mut cpu = cpu_times();
    let mut net = interfaces();
    let mut last = Instant::now();
    let mut interval = FIRST_INTERVAL;
    while stop.recv_timeout(interval) == Err(mpsc::RecvTimeoutError::Timeout) {
        let mut data = instant_stats();
        let next_cpu = cpu_times();
        let next_net = interfaces();
        let now = Instant::now();
        let seconds = (now - last).as_secs_f64();
        data["cpu"] = cpu
            .zip(next_cpu)
            .and_then(|((idle, total), (new_idle, new_total))| {
                let total = new_total.checked_sub(total)?;
                let idle = new_idle.checked_sub(idle)?;
                (total > 0 && idle <= total).then(|| 100. * (total - idle) as f64 / total as f64)
            })
            .into();
        let rates = net.as_ref().zip(next_net.as_ref()).map(|(before, after)| {
            let mut rx = 0;
            let mut tx = 0;
            for (interface, (received, sent)) in after {
                if let Some((old_rx, old_tx)) = before.get(interface) {
                    rx += received.saturating_sub(*old_rx);
                    tx += sent.saturating_sub(*old_tx);
                }
            }
            (rx as f64 / seconds, tx as f64 / seconds)
        });
        data["rx"] = rates.map(|r| r.0).into();
        data["tx"] = rates.map(|r| r.1).into();
        if tx.send(data).is_err() {
            break;
        }
        cpu = next_cpu;
        net = next_net;
        last = now;
        interval = INTERVAL;
    }
}

fn counter_values(counter: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    let (mut bytes, mut count) = (0, 0);
    unsafe {
        if counter.is_null()
            || PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                ptr::null_mut(),
            ) != PDH_MORE_DATA
        {
            return None;
        }
        // PDH writes aligned entries followed by their UTF-16 instance names in the same buffer.
        let mut buf = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, items) != 0
        {
            return None;
        }
        let mut values = Vec::new();
        for item in slice::from_raw_parts(items, count as usize) {
            if item.FmtValue.CStatus > PDH_CSTATUS_NEW_DATA {
                continue;
            }
            let mut len = 0;
            while *item.szName.add(len) != 0 {
                len += 1;
            }
            let name = String::from_utf16_lossy(slice::from_raw_parts(item.szName, len));
            values.push((name, item.FmtValue.Anonymous.doubleValue));
        }
        (!values.is_empty()).then_some(values)
    }
}

fn counter_value(counter: PDH_HCOUNTER) -> Option<f64> {
    if counter.is_null() {
        return None;
    }
    let mut value = PDH_FMT_COUNTERVALUE::default();
    (unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, ptr::null_mut(), &mut value) }
        == 0)
        .then(|| unsafe { value.Anonymous.doubleValue })
}

fn sample_gpu(tx: Sender<Value>, stop: Receiver<()>) {
    let mut query = ptr::null_mut();
    let mut engines = ptr::null_mut();
    let mut memory = ptr::null_mut();
    let mut read = ptr::null_mut();
    unsafe {
        if PdhOpenQueryW(ptr::null(), 0, &mut query) != 0 {
            return;
        }
        PdhAddEnglishCounterW(
            query,
            w!(r"\GPU Engine(*)\Utilization Percentage"),
            0,
            &mut engines,
        );
        PdhAddEnglishCounterW(
            query,
            w!(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            0,
            &mut memory,
        );
        PdhAddEnglishCounterW(
            query,
            w!(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
            0,
            &mut read,
        );
    }
    let mut interval = FIRST_INTERVAL;
    while !engines.is_null() || !memory.is_null() || !read.is_null() {
        let collected = unsafe { PdhCollectQueryData(query) } == 0;
        let gpu = collected
            .then(|| counter_values(engines))
            .flatten()
            .and_then(|values| {
                let mut totals = HashMap::new();
                for (name, usage) in &values {
                    let id = name
                        .split_once("_luid_")
                        .map_or(name.as_str(), |(_, id)| id);
                    *totals.entry(id).or_insert(0.) += usage;
                }
                totals
                    .into_values()
                    .reduce(f64::max)
                    .map(|v| v.clamp(0., 100.))
            });
        let vram = collected
            .then(|| counter_values(memory))
            .flatten()
            .map(|values| values.iter().map(|v| v.1).sum::<f64>());
        let disk = collected
            .then(|| counter_value(read))
            .flatten()
            .map(|value| value.max(0.));
        if tx.send(json!({"gpu":gpu,"vram":vram,"disk":disk})).is_err()
            || stop.recv_timeout(interval) != Err(mpsc::RecvTimeoutError::Timeout)
        {
            break;
        }
        interval = INTERVAL;
    }
    unsafe {
        PdhCloseQuery(query);
    }
}
