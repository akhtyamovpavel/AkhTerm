use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn formats_valid_asciicast_v2_header_and_events_with_escaping() {
    let hdr = format_cast_header(120, 36, 1_700_000_000, "Отладка \"SSH\"", "/bin/zsh");
    assert!(hdr.starts_with("{\"version\":2,\"width\":120,\"height\":36,\"timestamp\":1700000000"));
    assert!(hdr.ends_with('\n'));
    assert!(crate::sys::json_lite::parse_json(hdr.trim()).is_ok());

    let ev = format_cast_event(0.125, "o", "привет\r\n");
    assert!(ev.starts_with("[0.125000,\"o\","));
    assert!(crate::sys::json_lite::parse_json(ev.trim()).is_ok());
}

#[test]
fn reassembles_split_multibyte_utf8_sequences_across_chunks() {
    let mut pending = Vec::new();
    let full = "Привет мир 🚀".as_bytes();
    let part1 = decode_utf8_stream(&mut pending, &full[..3]);
    assert_eq!(part1, "П");
    assert_eq!(pending.len(), 1);
    let part2 = decode_utf8_stream(&mut pending, &full[3..]);
    assert_eq!(part2, "ривет мир 🚀");
    assert!(pending.is_empty());
}

#[test]
fn records_output_resize_and_scrubs_secrets_with_0600_cast_file() {
    let dir = std::env::temp_dir().join(format!("akhterm_cast_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let fake_vte = 0xDEAD_BEEFusize;
    let cast_path = start_recording_in(fake_vte, 100, 30, "Test Cast", &dir).unwrap();
    assert!(is_recording(fake_vte));
    let mode = fs::metadata(&cast_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    record_output(fake_vte, b"export TOKEN=sk-ant-api03-abcdef1234567890XYZ\r\n");
    record_resize(fake_vte, 140, 42);
    let summary = stop_recording(fake_vte).expect("summary");
    assert!(!is_recording(fake_vte));
    assert_eq!(summary.events, 2);

    let disk = fs::read_to_string(&cast_path).unwrap();
    let lines: Vec<&str> = disk.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[1].contains("[REDACTED:ANTHROPIC_KEY]") && !lines[1].contains("sk-ant-api03"));
    assert!(lines[2].contains(",\"r\",\"140x42\"]"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cast_recorder_modules_meet_grade_b_mi_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("cast_recorder.rs"));
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("cast_recorder_tests.rs"));
    assert!(mi >= 62.0, "cast_recorder.rs MI {mi:.2} < 62.0");
    assert!(test_mi >= 58.0, "cast_recorder_tests.rs MI {test_mi:.2} < 58.0");
}
