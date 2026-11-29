use super::*;

#[test]
fn redacts_api_keys_tokens_jwts_pem_and_url_credentials() {
    let sample = concat!(
        "Anthropic: sk-ant-api03-abcdef1234567890XYZ\n",
        "OpenAI: sk-proj-9876543210abcdefABCDEF\n",
        "GitHub: ghp_abcdefghijklmnopqrstuvwxyz123456\n",
        "GitHub PAT: github_pat_11AAAAAA_0123456789abcdefghijklmnopqrstuvwxyz\n",
        "Slack: xoxb-1234567890-abcdefghi\n",
        "AWS: AKIAIOSFODNN7EXAMPLE\n",
        "Google: AIzaSyDaGmWKa4JsXZ-HjGw7ISLn_3namBGt\n",
        "HuggingFace: hf_AbCdEfGhIjKlMnOpQrStUvWxYz\n",
        "Groq: gsk_AbCdEfGhIjKlMnOpQrStUvWxYz\n",
        "JWT: eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c\n",
        "Header: Authorization: Bearer supersecret_bearer_token_12345\n",
        "URL: https://deploy:s3cr3tP4ssw0rd@git.example.com/org/repo.git\n",
        "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAA=\n-----END OPENSSH PRIVATE KEY-----\n",
    );
    let res = redact_secrets(sample);
    assert!(res.count >= 13, "expected >= 13 redactions, got {}", res.count);
    for needle in [
        "sk-ant-api03", "sk-proj-987", "ghp_abc", "github_pat_", "xoxb-1234",
        "AKIAIOSFODNN7EXAMPLE", "AIzaSyDa", "hf_AbCd", "gsk_AbCd",
        "SflKxwRJSMe", "supersecret_bearer", "s3cr3tP4ssw0rd", "b3BlbnNzaC1rZXkt",
    ] {
        assert!(!res.text.contains(needle), "secret leaked: {needle} in:\n{}", res.text);
    }
    assert!(res.text.contains("https://deploy:[REDACTED:URL_SECRET]@git.example.com/org/repo.git"));
    assert!(res.text.contains("Authorization: Bearer [REDACTED:BEARER_TOKEN]"));
    assert!(res.text.contains("[REDACTED:PRIVATE_KEY]"));
}

#[test]
fn redacts_env_assignments_but_preserves_placeholders_and_normal_text() {
    let sample = concat!(
        "export OPENAI_API_KEY=\"my_live_secret_key_998877\"\n",
        "DATABASE_PASSWORD=very_secret_db_pass_42\n",
        "SAFE_API_KEY=$MY_ENV_VAR\n",
        "DOC_API_KEY=your_api_key_here\n",
        "commit 0123456789abcdef0123456789abcdef01234567\n",
        "https://github.com/akhtyamovpavel/AkhTerm\n",
    );
    let res = redact_secrets(sample);
    assert_eq!(res.count, 2);
    assert!(res.text.contains("export OPENAI_API_KEY=\"[REDACTED:SECRET]\""));
    assert!(res.text.contains("DATABASE_PASSWORD=[REDACTED:SECRET]"));
    assert!(res.text.contains("SAFE_API_KEY=$MY_ENV_VAR"));
    assert!(res.text.contains("DOC_API_KEY=your_api_key_here"));
    assert!(res.text.contains("0123456789abcdef0123456789abcdef01234567"));
    assert!(res.text.contains("https://github.com/akhtyamovpavel/AkhTerm"));
}

#[test]
fn toggle_controls_scrub_for_export() {
    let raw = "token=ghp_abcdefghijklmnopqrstuvwxyz123456";
    set_enabled(true);
    assert_eq!(scrub_for_export(raw), "token=[REDACTED:GITHUB_TOKEN]");
    set_enabled(false);
    assert_eq!(scrub_for_export(raw), raw);
    set_enabled(true);
}

#[test]
fn secret_redact_modules_meet_grade_b_mi_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("secret_redact.rs"));
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("secret_redact_tests.rs"));
    assert!(mi >= 62.0, "secret_redact.rs MI {mi:.2} < 62.0");
    assert!(test_mi >= 58.0, "secret_redact_tests.rs MI {test_mi:.2} < 58.0");
}
