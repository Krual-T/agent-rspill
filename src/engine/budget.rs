/// Bound `text` to `max_lines` and `max_bytes` while preserving ~60% head + ~40% tail
/// on clean UTF-8 line boundaries whenever possible.
pub fn bound(text: &str, max_lines: usize, max_bytes: usize) -> (String, bool) {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= max_lines && text.len() <= max_bytes {
        return (text.to_string(), false);
    }

    let max_lines = max_lines.max(2);
    let max_bytes = max_bytes.max(128);

    // Special case: very few lines (e.g. 1 giant line) exceeding byte budget.
    if lines.len() <= 2 && text.len() > max_bytes {
        let marker = " ... [rspill clipped] ... ";
        let avail = max_bytes.saturating_sub(marker.len());
        let head_budget = (avail * 3) / 5;
        let tail_budget = avail.saturating_sub(head_budget);
        let head_str = take_utf8_prefix(text, head_budget);
        let tail_str = take_utf8_suffix(text, tail_budget);
        return (format!("{head_str}{marker}{tail_str}"), true);
    }

    let marker_reserve = 48usize;
    let usable_bytes = max_bytes.saturating_sub(marker_reserve);
    let head_byte_budget = (usable_bytes * 3) / 5;
    let tail_byte_budget = usable_bytes.saturating_sub(head_byte_budget);

    let max_head_lines = ((max_lines.saturating_sub(1)) * 3 / 5).max(1);
    let max_tail_lines = max_lines.saturating_sub(1).saturating_sub(max_head_lines);

    let mut head_count = 0usize;
    let mut head_bytes = 0usize;
    while head_count < lines.len() && head_count < max_head_lines {
        let line_len = lines[head_count].len() + 1;
        if head_count > 0 && head_bytes + line_len > head_byte_budget {
            break;
        }
        if head_count == 0 && line_len > head_byte_budget {
            // Single very long first line: include it clipped later if needed
            head_count = 1;
            break;
        }
        head_bytes += line_len;
        head_count += 1;
    }

    let mut tail_count = 0usize;
    let mut tail_bytes = 0usize;
    let remaining_after_head = lines.len().saturating_sub(head_count);
    while tail_count < remaining_after_head && tail_count < max_tail_lines {
        let idx = lines.len() - 1 - tail_count;
        let line_len = lines[idx].len() + 1;
        if tail_count > 0 && tail_bytes + line_len > tail_byte_budget {
            break;
        }
        if tail_count == 0 && line_len > tail_byte_budget {
            tail_count = 1;
            break;
        }
        tail_bytes += line_len;
        tail_count += 1;
    }

    let omitted = lines.len().saturating_sub(head_count + tail_count);
    if omitted == 0 && text.len() <= max_bytes {
        return (text.to_string(), false);
    }

    let mut parts: Vec<String> = Vec::with_capacity(head_count + tail_count + 1);
    for (idx, line) in lines.iter().take(head_count).enumerate() {
        if idx == 0 && line.len() > head_byte_budget {
            parts.push(format!(
                "{}...",
                take_utf8_prefix(line, head_byte_budget.saturating_sub(3))
            ));
        } else {
            parts.push((*line).to_string());
        }
    }

    if omitted > 0 {
        parts.push(format!("... [rspill: omitted {omitted} lines] ..."));
    }

    let tail_start = lines.len().saturating_sub(tail_count);
    for (offset, line) in lines[tail_start..].iter().enumerate() {
        if offset == tail_count.saturating_sub(1) && line.len() > tail_byte_budget {
            parts.push(format!(
                "...{}",
                take_utf8_suffix(line, tail_byte_budget.saturating_sub(3))
            ));
        } else {
            parts.push((*line).to_string());
        }
    }

    let mut result = parts.join("\n");
    if result.len() > max_bytes {
        result = take_utf8_prefix(&result, max_bytes).to_string();
        if let Some(pos) = result.rfind('\n') {
            if pos > 0 {
                result.truncate(pos);
            }
        }
    }
    (result, true)
}

fn take_utf8_prefix(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn take_utf8_suffix(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut start = s.len() - max_bytes;
    while start < s.len() && !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}
