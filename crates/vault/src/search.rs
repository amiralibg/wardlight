//! Fuzzy search and sorting for the entry list.

use crate::model::Entry;

/// Scores `query` as a case-insensitive subsequence of `text`. Higher is
/// better; `None` means no match. Contiguous runs, word starts and a
/// match at the very start score extra.
pub fn fuzzy_score(text: &str, query: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let q: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut ti = 0;
    let mut prev: Option<usize> = None;
    for &qc in &q {
        let pos = (ti..t.len()).find(|&i| t[i] == qc)?;
        score += 1;
        if pos == 0 {
            score += 8;
        } else if !t[pos - 1].is_alphanumeric() {
            score += 6;
        }
        if prev == Some(pos.wrapping_sub(1)) {
            score += 5;
        } else if let Some(p) = prev {
            score -= ((pos - p - 1) as i32).min(5);
        }
        prev = Some(pos);
        ti = pos + 1;
    }
    if t.windows(q.len()).any(|w| w == q.as_slice()) {
        score += 10;
    }
    Some(score)
}

/// Best score of one search term against an entry's title (weighted), username, domain/URL and tags.
fn term_score(e: &Entry, term: &str) -> Option<i32> {
    [
        fuzzy_score(&e.title, term).map(|s| s * 3),
        fuzzy_score(&e.username, term).map(|s| s * 2),
        fuzzy_score(e.domain(), term).map(|s| s * 2),
        fuzzy_score(&e.url, term),
        e.tags.iter().filter_map(|t| fuzzy_score(t, term)).max().map(|s| s * 2),
    ]
    .into_iter()
    .flatten()
    .max()
}

/// Indices of matching entries, best first. Every whitespace-separated term must match.
/// An empty query matches everything in the original order.
pub fn search(entries: &[Entry], query: &str) -> Vec<usize> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    if terms.is_empty() {
        return (0..entries.len()).collect();
    }
    let mut hits: Vec<(usize, i32)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| terms.iter().map(|t| term_score(e, t)).sum::<Option<i32>>().map(|s| (i, s)))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.into_iter().map(|(i, _)| i).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Title,
    Updated,
    Created,
}

/// Sorts indices in place. Favorites come first when `favorites_first`.
pub fn sort(entries: &[Entry], idx: &mut [usize], by: SortBy, favorites_first: bool) {
    idx.sort_by(|&a, &b| {
        let (a, b) = (&entries[a], &entries[b]);
        let fav = if favorites_first { b.favorite.cmp(&a.favorite) } else { std::cmp::Ordering::Equal };
        fav.then_with(|| match by {
            SortBy::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            SortBy::Updated => b.updated_at.cmp(&a.updated_at),
            SortBy::Created => b.created_at.cmp(&a.created_at),
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(title: &str, user: &str, url: &str, tags: &[&str]) -> Entry {
        let mut e = Entry::new(title);
        e.username = user.into();
        e.url = url.into();
        e.tags = tags.iter().map(|s| s.to_string()).collect();
        e
    }

    #[test]
    fn fuzzy_basics() {
        assert!(fuzzy_score("GitHub", "gh").is_some());
        assert!(fuzzy_score("GitHub", "hg").is_none());
        assert!(fuzzy_score("GitHub", "git") > fuzzy_score("Digital", "git"));
    }

    #[test]
    fn searches_all_fields_and_ranks_title() {
        let list = vec![
            e("Proton Mail", "me@proton.me", "https://mail.proton.me", &["email"]),
            e("Bank", "alice", "https://bank.example", &["money"]),
            e("Mailchimp", "ops", "https://mailchimp.com", &[]),
        ];
        assert_eq!(search(&list, "money"), [1]);
        assert_eq!(search(&list, "alice"), [1]);
        let mail = search(&list, "mail");
        assert_eq!(mail.len(), 2);
        assert_eq!(search(&list, "mail proton"), [0]);
        assert_eq!(search(&list, "").len(), 3);
    }

    #[test]
    fn sorting() {
        let mut list = vec![e("b", "", "", &[]), e("A", "", "", &[]), e("c", "", "", &[])];
        list[2].favorite = true;
        let mut idx = vec![0, 1, 2];
        sort(&list, &mut idx, SortBy::Title, true);
        assert_eq!(idx, [2, 1, 0]);
    }
}
