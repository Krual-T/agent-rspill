pub fn clean_text(s: &str, strip_ansi: bool, collapse_cr: bool, dedup: bool) -> String {
    let normalized = s.replace("\r\n", "\n");
    let trailing_newline = normalized.ends_with('\n');

    let mut cleaned_lines: Vec<String> = Vec::new();
    for raw_line in normalized.split('\n') {
        let mut line = if collapse_cr && raw_line.contains('\r') {
            collapse_carriage_returns(raw_line)
        } else {
            raw_line.to_string()
        };

        if strip_ansi && line.contains('\x1b') {
            line = strip_ansi_sequences(&line);
        }

        cleaned_lines.push(line);
    }

    // `split('\n')` adds a trailing empty element when input ended with `\n`.
    if trailing_newline && cleaned_lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        cleaned_lines.pop();
    }

    let final_lines = if dedup {
        fold_consecutive_duplicates(cleaned_lines)
    } else {
        cleaned_lines
    };

    let mut out = final_lines.join("\n");
    if trailing_newline && !out.is_empty() {
        out.push('\n');
    }
    out
}

fn collapse_carriage_returns(line: &str) -> String {
    // Terminal progress bars overwrite the current line with bare `\r`.
    // Keep the final non-empty frame (or empty string if all frames were blank).
    let mut last_non_empty: Option<&str> = None;
    for seg in line.split('\r') {
        if !seg.is_empty() {
            last_non_empty = Some(seg);
        }
    }
    last_non_empty.unwrap_or("").to_string()
}

pub fn strip_ansi_sequences(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == 0x1b {
            if i + 1 >= bytes.len() {
                break;
            }
            match bytes[i + 1] {
                b'[' => {
                    // CSI sequence: ESC [ ... final byte 0x40..=0x7E
                    i += 2;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                b']' => {
                    // OSC sequence: ESC ] ... BEL (0x07) or ST (ESC \)
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    // 2-byte ESC sequence
                    i += 2;
                }
            }
            continue;
        }
        // Safe UTF-8 step
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn fold_consecutive_duplicates(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let mut j = i + 1;
        while j < lines.len() && lines[j] == lines[i] {
            j += 1;
        }
        let count = j - i;
        if lines[i].trim().is_empty() {
            // Collapse 3+ consecutive blank lines into a single blank line without noise markers.
            let keep = count.min(2);
            for _ in 0..keep {
                out.push(lines[i].clone());
            }
        } else if count >= 3 {
            out.push(lines[i].clone());
            out.push(format!("[repeated {count}x]"));
        } else {
            for item in &lines[i..j] {
                out.push(item.clone());
            }
        }
        i = j;
    }
    out
}
