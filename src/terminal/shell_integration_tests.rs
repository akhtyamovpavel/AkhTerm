use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_HOME_SEQ: AtomicUsize = AtomicUsize::new(1);

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("akhterm_sh_{tag}_{}_{}", std::process::id(), TEST_HOME_SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn snippets_include_akhterm_pane_guard_osc7_and_osc133_markers() {
    for target in ShellTarget::ALL {
        let code = shell_snippet_content(target);
        assert!(code.contains("AKHTERM_PANE_ID") && code.contains("133;A") && code.contains("133;B") && code.contains("133;C") && code.contains("133;D") && code.contains("file://"));
        assert!(!code.contains("->") && !code.contains('→'));
    }
}

#[test]
fn fresh_home_reports_all_shells_not_installed() {
    let home = temp_home("fresh");
    let all = inspect_all_shells(&home);
    assert!(all.iter().all(|(_, st)| *st == ShellInstallStatus::NotInstalled));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn install_all_is_idempotent_preserves_user_rc_lines_and_uninstalls_cleanly() {
    let home = temp_home("merge");
    fs::write(home.join(".bashrc"), "# user bashrc\nexport EDITOR=vim\n").unwrap();
    fs::write(home.join(".zshrc"), "# user zshrc\nsetopt HIST_IGNORE_DUPS\n").unwrap();
    let first = install_all_shells(&home).unwrap();
    assert!(first.iter().all(|r| r.changed && r.status == ShellInstallStatus::Installed));
    let second = install_all_shells(&home).unwrap();
    assert!(second.iter().all(|r| !r.changed && r.status == ShellInstallStatus::Installed));
    let bashrc = fs::read_to_string(home.join(".bashrc")).unwrap();
    assert!(bashrc.contains("# user bashrc\nexport EDITOR=vim") && bashrc.contains(BLOCK_BEGIN));
    for target in ShellTarget::ALL {
        assert!(uninstall_shell(&home, target).unwrap().changed);
        assert_eq!(inspect_shell(&home, target), ShellInstallStatus::NotInstalled);
    }
    assert!(fs::read_to_string(home.join(".bashrc")).unwrap().contains("export EDITOR=vim"));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn detects_outdated_snippet_and_refuses_unmanaged_fish_file() {
    let home = temp_home("outdated");
    install_shell(&home, ShellTarget::Bash).unwrap();
    fs::write(ShellTarget::Bash.snippet_path(&home), "# old akhterm\n").unwrap();
    assert_eq!(inspect_shell(&home, ShellTarget::Bash), ShellInstallStatus::Outdated);

    let fish_rc = ShellTarget::Fish.rc_path(&home);
    fs::create_dir_all(fish_rc.parent().unwrap()).unwrap();
    fs::write(&fish_rc, "# user custom fish config\n").unwrap();
    assert!(install_shell(&home, ShellTarget::Fish).is_err());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn shell_integration_modules_meet_grade_b_mi_gate() {
    let (sloc, cc, mi) = crate::mi::compute_file_mi(include_str!("shell_integration.rs"));
    assert!(mi >= 62.0, "shell_integration.rs MI {mi:.2} < 62.0 (sloc={sloc}, cc={cc})");
    let (_, _, ui_mi) = crate::mi::compute_file_mi(include_str!("../ui/shell_section.rs"));
    assert!(ui_mi >= 60.0, "shell_section.rs MI {ui_mi:.2} < 60.0");
    let (_, _, t_mi) = crate::mi::compute_file_mi(include_str!("shell_integration_tests.rs"));
    assert!(t_mi >= 58.0, "shell_integration_tests.rs MI {t_mi:.2} < 58.0");
}
