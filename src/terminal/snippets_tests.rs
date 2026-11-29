use super::*;
use crate::proc_radar::tests::{pump_gtk_events, with_headless_gtk};

#[test]
fn parses_two_and_three_column_snippets_and_overrides_by_title() {
    let dir = std::env::temp_dir().join(format!("akhterm_snip_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let (repo, cfg, home) = (dir.join("repo"), dir.join("cfg"), dir.join("home"));
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&cfg).unwrap();
    fs::create_dir_all(&home).unwrap();

    fs::write(repo.join(".akhterm-snippets"), "# comment\nDeploy | ./deploy.sh {{env:staging}} | Rollout build\nTail Logs | kubectl logs -f {{pod}}\n").unwrap();
    fs::write(cfg.join("snippets.conf"), "deploy | ./old-deploy.sh\nRestart | sudo systemctl restart {{svc:nginx}}\n").unwrap();

    let list = discover_snippets(&[repo], &cfg, &home);
    assert_eq!(list.len(), 3);
    assert_eq!(list[0].command, "./deploy.sh {{env:staging}}");
    assert_eq!(list[0].source_label, "repo");
    assert_eq!(list[1].description, "");
    assert_eq!(list[2].source_label, "global");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extracts_deduped_variables_and_renders_with_defaults() {
    let cmd = "ssh {{host}} 'journalctl -u {{svc:akhterm}} -n {{lines:100}} && echo {{host}}'";
    let vars = extract_template_vars(cmd);
    assert_eq!(vars, vec![
        TemplateVar { name: "host".into(), default: None },
        TemplateVar { name: "svc".into(), default: Some("akhterm".into()) },
        TemplateVar { name: "lines".into(), default: Some("100".into()) },
    ]);
    let mut vals = HashMap::new();
    vals.insert("host".into(), "prod-1".into());
    vals.insert("lines".into(), "250".into());
    assert_eq!(render_template(cmd, &vals), "ssh prod-1 'journalctl -u akhterm -n 250 && echo prod-1'");
}

#[test]
fn pushes_palette_items_for_cast_sync_and_snippets() {
    let src = PaletteSource {
        sessions: &[], tmux_items: &[], profiles: &[], ssh_hosts: &[],
        briefs_dir: None, extra_handoffs: &[], active_git: None, active_is_worktree: false,
    };
    let mut items = Vec::new();
    push_palette_items(&src, UiLocale::En, &mut items);
    assert!(items.iter().any(|i| i.action == PaletteAction::ToggleCastRecording));
    assert!(items.iter().any(|i| i.action == PaletteAction::ToggleSyncInput));
}

#[test]
fn headless_broadway_renders_snippet_variable_prompt_in_ru_and_en() {
    with_headless_gtk(|| unsafe {
        let parent = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        let vars = vec![
            TemplateVar { name: "env".into(), default: Some("prod".into()) },
            TemplateVar { name: "tag".into(), default: None },
        ];
        for locale in [UiLocale::Ru, UiLocale::En] {
            let (dlg, inputs) = build_snippet_prompt_dialog(parent, "Deploy", "./deploy.sh {{env}} {{tag}}", &vars, locale);
            assert!(!dlg.is_null() && inputs.len() == 2);
            let got = read_prompt_values(&inputs);
            assert_eq!(got.get("env").map(String::as_str), Some("prod"));
            pump_gtk_events();
            gtk_widget_destroy(dlg);
            pump_gtk_events();
        }
        gtk_widget_destroy(parent);
        pump_gtk_events();
    });
}

#[test]
fn snippets_modules_meet_grade_b_mi_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("snippets.rs"));
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("snippets_tests.rs"));
    assert!(mi >= 62.0, "snippets.rs MI {mi:.2} < 62.0");
    assert!(test_mi >= 58.0, "snippets_tests.rs MI {test_mi:.2} < 58.0");
}
