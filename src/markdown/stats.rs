//! Document statistics for the status bar.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DocStats {
    pub lines: usize,
    pub words: usize,
    pub chars: usize,
    pub reading_minutes: usize,
}

impl DocStats {
    pub fn compute(text: &str) -> Self {
        let lines = if text.is_empty() {
            1
        } else {
            text.bytes().filter(|&b| b == b'\n').count() + usize::from(!text.ends_with('\n'))
        };
        let words = text.split_whitespace().count();
        let chars = text.chars().count();
        // Assume ~220 WPM reading speed.
        let reading_minutes = if words == 0 { 0 } else { words.div_ceil(220) };
        DocStats {
            lines,
            words,
            chars,
            reading_minutes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_compute_words_and_reading_time() {
        let stats = DocStats::compute("eins zwei drei\nvier fünf");
        assert_eq!(stats.lines, 2);
        assert_eq!(stats.words, 5);
        assert_eq!(stats.reading_minutes, 1);
    }
}
