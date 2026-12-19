//! Zero-crate Linux `statvfs64` disk free-space monitor and alert thresholds.

use std::ffi::{c_char, c_int, c_uint, c_ulong, CString};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::AlertLevel;

const BYTES_PER_KIB: f64 = 1024.0;
const BYTES_PER_MIB: f64 = 1024.0 * 1024.0;
const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const BYTES_PER_TIB: f64 = BYTES_PER_GIB * 1024.0;

#[repr(C)]
struct StatVfs64 {
    f_bsize: c_ulong,
    f_frsize: c_ulong,
    f_blocks: u64,
    f_bfree: u64,
    f_bavail: u64,
    f_files: u64,
    f_ffree: u64,
    f_favail: u64,
    f_fsid: c_ulong,
    #[cfg(target_pointer_width = "32")]
    __f_unused: c_int,
    f_flag: c_ulong,
    f_namemax: c_ulong,
    f_type: c_uint,
    __f_spare: [c_int; 5],
}

extern "C" {
    fn statvfs64(path: *const c_char, buf: *mut StatVfs64) -> c_int;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskInfo {
    pub total_bytes: u64,
    pub avail_bytes: u64,
    pub used_bytes: u64,
}

impl DiskInfo {
    pub fn avail_gib(self) -> f64 {
        self.avail_bytes as f64 / BYTES_PER_GIB
    }

    pub fn used_pct(self) -> f64 {
        let denom = self.used_bytes.saturating_add(self.avail_bytes);
        if denom == 0 {
            return 0.0;
        }
        (self.used_bytes as f64 * 100.0 / denom as f64).clamp(0.0, 100.0)
    }
}

fn mul_u64_sat(blocks: u64, unit: u64) -> u64 {
    u64::try_from(u128::from(blocks) * u128::from(unit)).unwrap_or(u64::MAX)
}

pub fn read_disk_for_path(path: &Path) -> Option<DiskInfo> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut raw = MaybeUninit::<StatVfs64>::zeroed();
    if unsafe { statvfs64(c_path.as_ptr(), raw.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { raw.assume_init() };
    let unit = u64::from(if st.f_frsize > 0 { st.f_frsize } else { st.f_bsize });
    let total_bytes = mul_u64_sat(st.f_blocks, unit);
    if total_bytes == 0 {
        return None;
    }
    let avail_bytes = mul_u64_sat(st.f_bavail, unit).min(total_bytes);
    let free_bytes = mul_u64_sat(st.f_bfree, unit).min(total_bytes);
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    Some(DiskInfo { total_bytes, avail_bytes, used_bytes })
}

pub fn read_live_disk(preferred_cwd: Option<&str>) -> Option<DiskInfo> {
    if let Some(cwd) = preferred_cwd.filter(|s| !s.is_empty()) {
        if let Some(info) = read_disk_for_path(Path::new(cwd)) {
            return Some(info);
        }
    }
    let home = crate::paths::home_dir();
    read_disk_for_path(Path::new(&home)).or_else(|| read_disk_for_path(Path::new("/")))
}

pub fn disk_alert(disk: Option<DiskInfo>) -> AlertLevel {
    let Some(d) = disk else { return AlertLevel::Normal };
    let avail_g = d.avail_gib();
    let pct = d.used_pct();
    if avail_g < 2.0 || (avail_g < 5.0 && pct >= 50.0) || pct >= 95.0 {
        AlertLevel::Hot
    } else if avail_g < 5.0 || (avail_g < 15.0 && pct >= 70.0) || pct >= 88.0 {
        AlertLevel::Warn
    } else {
        AlertLevel::Normal
    }
}

pub fn format_disk_bytes_compact(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= BYTES_PER_TIB {
        format!("{:.1}T", b / BYTES_PER_TIB)
    } else if b >= BYTES_PER_GIB * 10.0 {
        format!("{:.0}G", b / BYTES_PER_GIB)
    } else if b >= BYTES_PER_GIB {
        format!("{:.1}G", b / BYTES_PER_GIB)
    } else if b >= BYTES_PER_MIB {
        format!("{:.0}M", b / BYTES_PER_MIB)
    } else {
        format!("{:.0}K", b / BYTES_PER_KIB)
    }
}

pub fn format_disk_bytes_long(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= BYTES_PER_TIB {
        format!("{:.2} TiB", b / BYTES_PER_TIB)
    } else if b >= BYTES_PER_GIB {
        format!("{:.1} GiB", b / BYTES_PER_GIB)
    } else if b >= BYTES_PER_MIB {
        format!("{:.0} MiB", b / BYTES_PER_MIB)
    } else {
        format!("{:.0} KiB", b / BYTES_PER_KIB)
    }
}

pub fn format_disk_pill(disk: DiskInfo) -> String {
    let sz = format_disk_bytes_compact(disk.avail_bytes);
    match disk_alert(Some(disk)) {
        AlertLevel::Hot => format!("⚠ Disk {sz}!"),
        AlertLevel::Warn => format!("⚠ Disk {sz}"),
        AlertLevel::Normal => format!("Disk {sz}"),
    }
}

pub fn format_disk_popover_rows(disk: Option<DiskInfo>, free_word: &str) -> (String, String) {
    let Some(d) = disk else {
        return ("—".to_owned(), "—".to_owned());
    };
    let main = format!("{} {free_word} · {:.0}%", format_disk_bytes_long(d.avail_bytes), 100.0 - d.used_pct());
    let used = format!("{} / {}", format_disk_bytes_long(d.used_bytes), format_disk_bytes_long(d.total_bytes));
    (main, used)
}

pub fn format_disk_trigger_banner(disk: DiskInfo, level: AlertLevel, is_ru: bool) -> Option<String> {
    let avail = format_disk_bytes_long(disk.avail_bytes);
    let pct = disk.used_pct().round() as u32;
    match (level, is_ru) {
        (AlertLevel::Hot, true) => Some(format!("⚠ Критически мало места на диске: свободно {avail}, занято {pct}%")),
        (AlertLevel::Warn, true) => Some(format!("⚠ Мало места на диске: свободно {avail}, занято {pct}%")),
        (AlertLevel::Hot, false) => Some(format!("⚠ Critical low disk space: {avail} free, {pct}% used")),
        (AlertLevel::Warn, false) => Some(format!("⚠ Low disk space: {avail} free, {pct}% used")),
        (AlertLevel::Normal, _) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gib(n: f64) -> u64 {
        (n * BYTES_PER_GIB) as u64
    }

    fn mk_disk(total_g: f64, avail_g: f64) -> DiskInfo {
        let total_bytes = gib(total_g);
        let avail_bytes = gib(avail_g);
        DiskInfo { total_bytes, avail_bytes, used_bytes: total_bytes.saturating_sub(avail_bytes) }
    }

    #[test]
    fn disk_alert_thresholds_cover_large_ssd_and_small_volumes() {
        assert_eq!(disk_alert(Some(mk_disk(512.0, 120.0))), AlertLevel::Normal);
        assert_eq!(disk_alert(Some(mk_disk(512.0, 50.0))), AlertLevel::Warn);
        assert_eq!(disk_alert(Some(mk_disk(512.0, 20.0))), AlertLevel::Hot);
        assert_eq!(disk_alert(Some(mk_disk(100.0, 12.0))), AlertLevel::Warn);
        assert_eq!(disk_alert(Some(mk_disk(100.0, 4.2))), AlertLevel::Hot);
        assert_eq!(disk_alert(Some(mk_disk(8.0, 7.5))), AlertLevel::Normal);
        assert_eq!(disk_alert(Some(mk_disk(8.0, 1.5))), AlertLevel::Hot);
    }

    #[test]
    fn disk_pill_and_popover_formatters_work() {
        assert_eq!(format_disk_pill(mk_disk(512.0, 120.0)), "Disk 120G");
        assert_eq!(format_disk_pill(mk_disk(100.0, 11.4)), "⚠ Disk 11G");
        assert_eq!(format_disk_pill(mk_disk(256.0, 3.2)), "⚠ Disk 3.2G!");
        let (main, used) = format_disk_popover_rows(Some(mk_disk(500.0, 48.2)), "free");
        assert_eq!(main, "48.2 GiB free · 10%");
        assert_eq!(used, "451.8 GiB / 500.0 GiB");
    }

    #[test]
    fn disk_trigger_banners_cover_ru_en_and_normal() {
        let hot = mk_disk(256.0, 3.2);
        let ru = format_disk_trigger_banner(hot, AlertLevel::Hot, true).unwrap();
        let en = format_disk_trigger_banner(mk_disk(100.0, 11.0), AlertLevel::Warn, false).unwrap();
        assert!(ru.contains("Критически мало места на диске") && ru.contains("3.2 GiB, занято 99%"));
        assert!(en.contains("Low disk space") && en.contains("11.0 GiB free, 89% used"));
        assert!(format_disk_trigger_banner(mk_disk(256.0, 80.0), AlertLevel::Normal, false).is_none());
    }

    #[test]
    fn live_statvfs_reads_root_and_tmp() {
        let info = read_disk_for_path(Path::new("/")).expect("statvfs /");
        assert!(info.total_bytes > 0 && info.avail_bytes <= info.total_bytes);
        assert!(read_live_disk(Some("/tmp")).is_some());
    }

    #[test]
    fn sys_disk_module_meets_mi_gate() {
        let (_, _, mi) = crate::mi::compute_file_mi(include_str!("sys_disk.rs"));
        assert!(mi >= 60.0, "sys_disk.rs MI = {mi:.2}");
    }
}
