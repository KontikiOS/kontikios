//! Pixel-width word wrapping for Unicode text.

use kon_render::{measure_text, TextStyle};

/// Wraps text to `max_width` panel pixels in `style`, preserving explicit line
/// breaks and collapsing runs of whitespace. Long words are split by character
/// without breaking UTF-8 sequences.
pub fn wrap_text(text: &str, max_width: u32, style: TextStyle) -> Vec<String> {
    let max_width = max_width.max(1);
    let mut lines = Vec::new();

    for paragraph in text.split('\n') {
        if paragraph.trim().is_empty() {
            lines.push(String::new());
            continue;
        }

        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            if !current.is_empty() {
                let mut candidate = current.clone();
                candidate.push(' ');
                candidate.push_str(word);
                if measure_text(&candidate, style).width <= max_width {
                    current = candidate;
                    continue;
                }
                lines.push(std::mem::take(&mut current));
            }

            if measure_text(word, style).width <= max_width {
                current = word.to_string();
                continue;
            }

            let mut chunk = String::new();
            for ch in word.chars() {
                let mut probe = chunk.clone();
                probe.push(ch);
                if !chunk.is_empty() && measure_text(&probe, style).width > max_width {
                    lines.push(std::mem::take(&mut chunk));
                }
                chunk.push(ch);
            }
            current = chunk;
        }

        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_on_word_boundaries_in_pixels() {
        let style = TextStyle::sans(20);
        let width = measure_text("one two", style).width;
        assert_eq!(
            wrap_text("one two three four", width, style),
            vec!["one two", "three", "four"]
        );
    }

    #[test]
    fn keeps_explicit_breaks() {
        let style = TextStyle::sans(20);
        assert_eq!(wrap_text("a\n\nb", 1000, style), vec!["a", "", "b"]);
    }

    #[test]
    fn hard_splits_long_words_and_cyrillic() {
        let style = TextStyle::sans(20);
        let width = measure_text("abc", style).width;
        let lines = wrap_text("abcdefgh", width, style);
        assert!(lines.len() > 1);
        assert!(lines
            .iter()
            .all(|line| { !line.is_empty() && measure_text(line, style).width <= width }));

        let cyrillic = wrap_text("Приветствуем читателя", width, style);
        assert!(cyrillic.len() > 1);
        assert!(cyrillic
            .iter()
            .all(|line| measure_text(line, style).width <= width));
    }
}
