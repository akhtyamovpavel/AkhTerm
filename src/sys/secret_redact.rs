//! Zero-dependency secret scrubber for exported Handoffs, Swarm briefs, CI logs, and Paste-Guard previews.

use std::sync::atomic::{AtomicBool, Ordering};

static REDACT_ENABLED: AtomicBool = AtomicBool::new(true);
const ENV_SECRET_SUFFIXES: [&str; 8] = [
    "API_KEY", "SECRET_KEY", "ACCESS_TOKEN", "AUTH_TOKEN",
    "PRIVATE_TOKEN", "CLIENT_SECRET", "PASSWORD", "BEARER_TOKEN",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedactResult { pub text: String, pub count: usize }

pub fn set_enabled(enabled: bool) {
    let val = enabled;
    REDACT_ENABLED.store(val, Ordering::Relaxed);
}

pub fn is_enabled() -> bool {
    REDACT_ENABLED.load(Ordering::Relaxed)
}

pub fn scrub_for_export(input: &str) -> String {
    if !is_enabled() {
        return input.to_owned();
    }
    redact_secrets(input).text
}

pub fn redact_secrets(input: &str) -> RedactResult {
    let (s1, c1) = scrub_pem_blocks(input);
    let (s2, c2) = scrub_url_credentials(&s1);
    let (s3, c3) = scrub_auth_headers(&s2);
    let (s4, c4) = scrub_prefixed_tokens(&s3);
    let (s5, c5) = scrub_env_assignments(&s4);
    RedactResult { text: s5, count: c1 + c2 + c3 + c4 + c5 }
}

fn push_redacted(out: &mut String, prefix: &str, label: &str, count: &mut usize) {
    if !prefix.is_empty() {
        out.push_str(prefix);
    }
    out.push_str(label);
    *count += 1;
}

fn find_pem_bounds(rest: &str) -> Option<(usize, usize)> {
    let hdr_end = rest.find('\n').unwrap_or(rest.len());
    let header = rest[..hdr_end].trim_end_matches('\r');
    if !header.contains("PRIVATE KEY-----") || header.contains("-----END") {
        return None;
    }
    let body = &rest[hdr_end..];
    let end_rel = body.find("-----END ")?;
    let close_rel = body[end_rel + 9..].find("-----")?;
    Some((hdr_end, hdr_end + end_rel + 14 + close_rel))
}

fn scrub_pem_blocks(input: &str) -> (String, usize) {
    let (mut out, mut count, mut cursor) = (String::with_capacity(input.len()), 0, 0);
    while let Some(rel) = input[cursor..].find("-----BEGIN ") {
        let start = cursor + rel;
        let Some((_, block_end)) = find_pem_bounds(&input[start..]) else {
            out.push_str(&input[cursor..start + 11]);
            cursor = start + 11;
            continue;
        };
        push_redacted(&mut out, &input[cursor..start], "[REDACTED:PRIVATE_KEY]", &mut count);
        cursor = start + block_end;
    }
    out.push_str(&input[cursor..]);
    (out, count)
}

fn find_scheme_pos(s: &str) -> Option<(usize, usize)> {
    match (s.find("http://").map(|p| (p, 7)), s.find("https://").map(|p| (p, 8))) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

fn parse_url_pass_range(rest: &str) -> Option<(usize, usize)> {
    let auth_len = rest.find(|c: char| matches!(c, '/' | '?' | '#') || c.is_whitespace()).unwrap_or(rest.len());
    let auth = &rest[..auth_len];
    let at = auth.find('@')?;
    let colon = auth[..at].find(':')?;
    let valid = colon > 0 && (at - colon - 1) >= 6 && !auth[colon + 1..at].starts_with("[REDACTED:");
    valid.then_some((colon + 1, at))
}

fn scrub_url_credentials(input: &str) -> (String, usize) {
    let (mut out, mut count, mut cursor) = (String::with_capacity(input.len()), 0, 0);
    while let Some((rel, slen)) = find_scheme_pos(&input[cursor..]) {
        let auth_start = cursor + rel + slen;
        if let Some((ps, pe)) = parse_url_pass_range(&input[auth_start..]) {
            push_redacted(&mut out, &input[cursor..auth_start + ps], "[REDACTED:URL_SECRET]", &mut count);
            cursor = auth_start + pe;
        } else {
            out.push_str(&input[cursor..auth_start]);
            cursor = auth_start;
        }
    }
    out.push_str(&input[cursor..]);
    (out, count)
}

fn auth_header_kind(rest: &str) -> Option<(usize, &'static str)> {
    if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case("bearer ") {
        return Some((7, "[REDACTED:BEARER_TOKEN]"));
    }
    if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("basic ") {
        return Some((6, "[REDACTED:BASIC_AUTH]"));
    }
    None
}

fn match_auth_header(input: &str, idx: usize) -> Option<(&'static str, usize, usize)> {
    let bytes = input.as_bytes();
    if idx > 0 && (bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_') { return None; }
    let rest = &input[idx..];
    let (kw, label) = auth_header_kind(rest)?;
    let tlen = rest[kw..].bytes().take_while(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')).count();
    (tlen >= 16 && !rest[kw..].starts_with("[REDACTED:")).then_some((label, kw, kw + tlen))
}

fn scrub_auth_headers(input: &str) -> (String, usize) {
    let (bytes, mut out, mut count, mut cursor, mut i) = (input.as_bytes(), String::with_capacity(input.len()), 0, 0, 0);
    while i < bytes.len() {
        if matches!(bytes[i], b'B' | b'b') {
            if let Some((label, kw, end_rel)) = match_auth_header(input, i) {
                push_redacted(&mut out, &input[cursor..i + kw], label, &mut count);
                i += end_rel;
                cursor = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&input[cursor..]);
    (out, count)
}

fn suffix_valid(tok: &str, prefix: &str, min_len: usize) -> bool {
    if !tok.starts_with(prefix) || tok.len() < min_len {
        return false;
    }
    tok[prefix.len()..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn classify_prefix_token(tok: &str) -> Option<&'static str> {
    if suffix_valid(tok, "sk-ant-", 20) { return Some("[REDACTED:ANTHROPIC_KEY]"); }
    if suffix_valid(tok, "sk-", 23) && tok[3..].bytes().any(|b| b.is_ascii_digit()) { return Some("[REDACTED:API_KEY]"); }
    if suffix_valid(tok, "github_pat_", 30) || ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"].iter().any(|p| suffix_valid(tok, p, 24)) {
        return Some("[REDACTED:GITHUB_TOKEN]");
    }
    if suffix_valid(tok, "glpat-", 20) { return Some("[REDACTED:GITLAB_TOKEN]"); }
    if ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"].iter().any(|p| suffix_valid(tok, p, 15)) { return Some("[REDACTED:SLACK_TOKEN]"); }
    classify_cloud_or_jwt(tok)
}

fn classify_cloud_or_jwt(tok: &str) -> Option<&'static str> {
    if (tok.starts_with("AKIA") || tok.starts_with("ASIA")) && tok.len() == 20 && tok.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        return Some("[REDACTED:AWS_KEY]");
    }
    if suffix_valid(tok, "AIza", 34) { return Some("[REDACTED:GOOGLE_KEY]"); }
    if suffix_valid(tok, "hf_", 23) { return Some("[REDACTED:HF_TOKEN]"); }
    if suffix_valid(tok, "gsk_", 24) { return Some("[REDACTED:GROQ_KEY]"); }
    classify_jwt(tok)
}

fn classify_jwt(tok: &str) -> Option<&'static str> {
    if !tok.starts_with("eyJ") {
        return None;
    }
    let ok = tok.split('.').count() == 3
        && tok.split('.').all(|p| p.len() >= 10 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    ok.then_some("[REDACTED:JWT]")
}

fn is_scan_delim_byte(b: u8) -> bool {
    if b.is_ascii_whitespace() {
        return true;
    }
    matches!(b, b'"' | b'\'' | b'`' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>' | b',' | b';' | b':' | b'=')
}

fn scrub_prefixed_tokens(input: &str) -> (String, usize) {
    let (bytes, mut out, mut count, mut cursor, mut i) = (input.as_bytes(), String::with_capacity(input.len()), 0, 0, 0);
    while i < bytes.len() {
        if is_scan_delim_byte(bytes[i]) { i += 1; continue; }
        let start = i;
        while i < bytes.len() && !is_scan_delim_byte(bytes[i]) { i += 1; }
        if let Some(label) = classify_prefix_token(&input[start..i]) {
            push_redacted(&mut out, &input[cursor..start], label, &mut count);
            cursor = i;
        }
    }
    out.push_str(&input[cursor..]);
    (out, count)
}

fn is_secret_env_key(raw_key: &str) -> bool {
    let key = raw_key.trim().strip_prefix("export ").map_or(raw_key.trim(), str::trim);
    let clean = key.trim_matches(|c| c == '"' || c == '\'').to_ascii_uppercase();
    let no_space = !clean.contains(' ');
    no_space && ENV_SECRET_SUFFIXES.iter().any(|suf| clean.ends_with(suf))
}

fn is_secret_env_val(val: &str) -> bool {
    let low = val.to_ascii_lowercase();
    let plain = val.len() >= 12 && !val.chars().any(char::is_whitespace);
    let non_ref = !val.starts_with('$') && !val.starts_with('<') && !val.starts_with("[REDACTED:");
    plain && non_ref && !["your_", "example", "changeme", "xxxx", "placeholder"].iter().any(|p| low.contains(p))
}

fn split_env_rhs(rhs: &str) -> (&'static str, &str, &str) {
    if let Some(s) = rhs.strip_prefix('"').and_then(|r| r.strip_suffix('"')) { return ("\"", s, "\""); }
    if let Some(s) = rhs.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) { return ("'", s, "'"); }
    let tok = rhs.split_whitespace().next().unwrap_or("");
    ("", tok, rhs.get(tok.len()..).unwrap_or(""))
}

fn redact_env_line(line: &str) -> Option<String> {
    let sep = line.find('=').or_else(|| line.find(':'))?;
    let (quote, inner, tail) = split_env_rhs(line[sep + 1..].trim());
    if !is_secret_env_key(&line[..sep]) || !is_secret_env_val(inner) {
        return None;
    }
    let lead_ws: String = line[sep + 1..].chars().take_while(|c| c.is_whitespace()).collect();
    Some(format!("{}{}{lead_ws}{quote}[REDACTED:SECRET]{quote}{tail}", &line[..sep], &line[sep..=sep]))
}

fn scrub_env_assignments(input: &str) -> (String, usize) {
    let (mut out, mut count) = (String::with_capacity(input.len()), 0);
    for seg in input.split_inclusive('\n') {
        let (body, nl) = seg.strip_suffix('\n').map_or((seg, ""), |b| (b, "\n"));
        if let Some(redacted) = redact_env_line(body) {
            push_redacted(&mut out, "", &redacted, &mut count);
        } else {
            out.push_str(body);
        }
        out.push_str(nl);
    }
    (out, count)
}

#[cfg(test)]
#[path = "secret_redact_tests.rs"]
mod tests;
