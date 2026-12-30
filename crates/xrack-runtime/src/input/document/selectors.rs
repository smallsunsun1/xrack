//! Bounded CSS selectors for the streaming HTML importer. Each nesting level
//! remembers which prefixes matched the current element, any ancestor and
//! earlier siblings. A long table never needs a DOM or a sibling history.
use super::DocumentError;
use super::DocumentError::Markup;
use html5gum::StartTag;

type Result<T> = std::result::Result<T, DocumentError>;

#[derive(Clone, Copy, Default)]
pub(super) struct Matches {
    here: u8,
    ancestors: u8,
    siblings: u8,
}

#[derive(Default)]
enum Relation {
    #[default]
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

enum MatchKind {
    Present,
    Equal,
    Word,
    Language,
    Prefix,
    Suffix,
    Contains,
}

struct Attribute {
    key: String,
    how: MatchKind,
    value: String,
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

impl Attribute {
    fn parse(input: &str) -> Result<Self> {
        let (key, how, value) = match input.trim().split_once('=') {
            None => (input.trim(), MatchKind::Present, ""),
            Some((left, right)) => {
                let (key, how) = match left.as_bytes().last() {
                    Some(b'~') => (&left[..left.len() - 1], MatchKind::Word),
                    Some(b'|') => (&left[..left.len() - 1], MatchKind::Language),
                    Some(b'^') => (&left[..left.len() - 1], MatchKind::Prefix),
                    Some(b'$') => (&left[..left.len() - 1], MatchKind::Suffix),
                    Some(b'*') => (&left[..left.len() - 1], MatchKind::Contains),
                    _ => (left, MatchKind::Equal),
                };
                let v = right.trim();
                let value = if let Some(q) = v.chars().next().filter(|c| matches!(c, '\'' | '"')) {
                    v[1..]
                        .strip_suffix(q)
                        .filter(|s| !s.contains(q))
                        .ok_or(Markup("invalid attribute selector string"))?
                } else if identifier(v) {
                    v
                } else {
                    return Err(Markup("invalid attribute selector value"));
                };
                (key.trim(), how, value)
            }
        };
        if !identifier(key) || value.contains('\\') {
            return Err(Markup("invalid selector attribute"));
        }
        Ok(Self {
            key: key.to_ascii_lowercase(),
            how,
            value: value.into(),
        })
    }

    fn matches(&self, tag: &StartTag<()>) -> bool {
        let Some(value) = tag.attributes.get(self.key.as_bytes()) else {
            return false;
        };
        let Ok(value) = std::str::from_utf8(&value.value) else {
            return false;
        };
        let v = self.value.as_str();
        match self.how {
            MatchKind::Present => true,
            MatchKind::Equal => value == v,
            MatchKind::Word => value.split_ascii_whitespace().any(|s| s == v),
            MatchKind::Language => {
                value == v || value.strip_prefix(v).is_some_and(|s| s.starts_with('-'))
            }
            MatchKind::Prefix => !v.is_empty() && value.starts_with(v),
            MatchKind::Suffix => !v.is_empty() && value.ends_with(v),
            MatchKind::Contains => !v.is_empty() && value.contains(v),
        }
    }
}

#[derive(Default)]
struct Term {
    tag: String,
    filters: Vec<Attribute>,
    relation: Relation,
}

impl Term {
    fn parse(
        mut input: &str,
        relation: Relation,
        counts: &mut (usize, usize, usize),
    ) -> Result<Self> {
        let mut result = Self {
            relation,
            ..Default::default()
        };
        let mut seen_id = false;
        let n = input.find(['.', '#', '[']).unwrap_or(input.len());
        if n > 0 && &input[..n] != "*" {
            if !identifier(&input[..n]) {
                return Err(Markup("unsupported stylesheet selector"));
            }
            result.tag = input[..n].to_ascii_lowercase();
            counts.2 += 1;
        }
        input = &input[n..];
        while let Some(prefix) = input.as_bytes().first() {
            if *prefix == b'[' {
                let n = input
                    .find(']')
                    .ok_or(Markup("unclosed attribute selector"))?;
                result.filters.push(Attribute::parse(&input[1..n])?);
                counts.1 += 1;
                input = &input[n + 1..];
                continue;
            }
            let (key, how) = match *prefix {
                b'.' => {
                    counts.1 += 1;
                    ("class", MatchKind::Word)
                }
                b'#' if !seen_id => {
                    counts.0 += 1;
                    seen_id = true;
                    ("id", MatchKind::Equal)
                }
                _ => return Err(Markup("invalid compound selector")),
            };
            input = &input[1..];
            let n = input.find(['.', '#', '[']).unwrap_or(input.len());
            if !identifier(&input[..n]) {
                return Err(Markup("unsupported stylesheet selector"));
            }
            result.filters.push(Attribute {
                key: key.into(),
                how,
                value: input[..n].into(),
            });
            input = &input[n..];
        }
        Ok(result)
    }

    fn matches(&self, tag: &StartTag<()>) -> bool {
        (self.tag.is_empty() || self.tag.as_bytes() == tag.name.as_slice())
            && self.filters.iter().all(|f| f.matches(tag))
    }
}

pub(super) struct Rule {
    terms: Vec<Term>,
    pub specificity: (usize, usize, usize),
    pub declarations: std::sync::Arc<str>,
}

pub(super) fn groups(input: &str) -> impl Iterator<Item = &str> {
    let mut attribute = false;
    input.split(move |c| match c {
        '[' => {
            attribute = true;
            false
        }
        ']' => {
            attribute = false;
            false
        }
        ',' => !attribute,
        _ => false,
    })
}

impl Rule {
    pub fn parse(mut input: &str, declarations: std::sync::Arc<str>) -> Result<Self> {
        if input.len() > 160 || input.is_empty() {
            return Err(Markup("empty or oversized selector"));
        }
        let mut terms = Vec::new();
        let mut specificity = (0, 0, 0);
        while !input.is_empty() {
            if terms.len() >= 8 {
                return Err(Markup("selector depth exceeded"));
            }
            let relation = match input.as_bytes()[0] {
                b'>' | b'+' | b'~' if terms.is_empty() => return Err(Markup("missing selector")),
                b'>' => Relation::Child,
                b'+' => Relation::Adjacent,
                b'~' => Relation::Sibling,
                _ => Relation::Descendant,
            };
            if !matches!(relation, Relation::Descendant) {
                input = input[1..].trim_start();
            }
            let mut attribute = false;
            let mut n = input.len();
            for (i, ch) in input.char_indices() {
                match ch {
                    '[' if !attribute => attribute = true,
                    ']' if attribute => attribute = false,
                    '[' | ']' => return Err(Markup("invalid selector brackets")),
                    _ if !attribute && (ch.is_whitespace() || matches!(ch, '>' | '+' | '~')) => {
                        n = i;
                        break;
                    }
                    _ => {}
                }
            }
            if attribute || n == 0 {
                return Err(Markup("missing selector term"));
            }
            terms.push(Term::parse(&input[..n], relation, &mut specificity)?);
            input = input[n..].trim_start();
        }
        Ok(Self {
            terms,
            specificity,
            declarations,
        })
    }

    pub fn advance(&self, tag: &StartTag<()>, parent: Matches, previous: &mut Matches) {
        let mut here = 0;
        for (i, term) in self.terms.iter().enumerate() {
            let candidates = match term.relation {
                Relation::Child => parent.here,
                Relation::Descendant => parent.ancestors,
                Relation::Adjacent => previous.here,
                Relation::Sibling => previous.siblings,
            };
            if (i == 0 || candidates & (1 << (i - 1)) != 0) && term.matches(tag) {
                here |= 1 << i;
            }
        }
        previous.here = here;
        previous.ancestors = parent.ancestors | here;
        previous.siblings |= here;
    }

    pub fn selected(&self, state: Matches) -> bool {
        state.here & (1 << (self.terms.len() - 1)) != 0
    }
}
