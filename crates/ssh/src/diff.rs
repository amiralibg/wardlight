//! A small line diff for previews (LCS-based; config files are short).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Same,
    Add,
    Del,
    /// A run of unchanged lines folded away; `text` says how many.
    Fold,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub op: Op,
    /// 1-based line number in the old text (for `Same` and `Del`).
    pub old: Option<usize>,
    /// 1-based line number in the new text (for `Same` and `Add`).
    pub new: Option<usize>,
    pub text: String,
}

/// Diffs `old` and `new` line by line, keeping `context` unchanged lines
/// around each change and folding the rest.
pub fn diff(old: &str, new: &str, context: usize) -> Vec<Line> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    // lcs[i][j] = LCS length of a[i..] and b[j..].
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let mut full = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            full.push(Line { op: Op::Same, old: Some(i + 1), new: Some(j + 1), text: a[i].to_owned() });
            i += 1;
            j += 1;
        } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            full.push(Line { op: Op::Del, old: Some(i + 1), new: None, text: a[i].to_owned() });
            i += 1;
        } else {
            full.push(Line { op: Op::Add, old: None, new: Some(j + 1), text: b[j].to_owned() });
            j += 1;
        }
    }
    // Fold long unchanged runs.
    let changed: Vec<usize> = full.iter().enumerate().filter(|(_, l)| l.op != Op::Same).map(|(k, _)| k).collect();
    let keep = |k: usize| changed.iter().any(|&c| k + context >= c && k <= c + context);
    let mut out = Vec::new();
    let mut run = 0usize;
    for (k, line) in full.into_iter().enumerate() {
        if line.op == Op::Same && !keep(k) {
            run += 1;
            continue;
        }
        if run > 0 {
            out.push(Line { op: Op::Fold, old: None, new: None, text: format!("{run} unchanged line{}", if run == 1 { "" } else { "s" }) });
            run = 0;
        }
        out.push(line);
    }
    if run > 0 {
        out.push(Line { op: Op::Fold, old: None, new: None, text: format!("{run} unchanged line{}", if run == 1 { "" } else { "s" }) });
    }
    out
}

/// (added, removed) line counts.
pub fn stats(lines: &[Line]) -> (usize, usize) {
    (lines.iter().filter(|l| l.op == Op::Add).count(), lines.iter().filter(|l| l.op == Op::Del).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_diff_and_folding() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let new = "a\nb\nc\nd\nE\nf\ng\nh\ni\n";
        let d = diff(old, new, 1);
        let ops: Vec<Op> = d.iter().map(|l| l.op).collect();
        assert_eq!(ops, [Op::Fold, Op::Same, Op::Del, Op::Add, Op::Same, Op::Fold, Op::Same, Op::Add]);
        assert_eq!(d[0].text, "3 unchanged lines");
        assert_eq!(stats(&d), (2, 1));
        assert_eq!(d[2].old, Some(5));
        assert_eq!(d[3].new, Some(5));
    }

    #[test]
    fn identical_is_one_fold() {
        let d = diff("x\ny\n", "x\ny\n", 2);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].op, Op::Fold);
    }
}
