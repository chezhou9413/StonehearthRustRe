//存档与反馈使用相同的本地日期和时分，按事件发生时的时区规则换算。
pub(crate) fn stamp(secs: u64) -> String {
    #[cfg(windows)]
    if let Some(tick) = secs.checked_add(11_644_473_600).and_then(|s| s.checked_mul(10_000_000)) {
        use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
        let ft = FILETIME { dwLowDateTime: tick as u32, dwHighDateTime: (tick >> 32) as u32 };
        //传入完整的时间结构，空时区指针表示玩家当前时区。
        unsafe {
            let mut utc: SYSTEMTIME = std::mem::zeroed();
            let mut t: SYSTEMTIME = std::mem::zeroed();
            if FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut t) != 0 {
                return format!("{}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
            }
        }
    }
    format!("{secs} UTC")
}
