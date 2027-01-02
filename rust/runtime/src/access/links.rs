use super::{AccessNode, is_single_link, items, key, named};
use super::actions::{acts, last, properties};
use crate::controls::actions::answers_link;
use crate::display::Hidden;
use crate::layout::page::{PageLayout, plain_text};
use crate::layout::tree::Kind;
use crate::model::Value;
use crate::session::Session;
use crate::values::{Result, Values};
use std::ops::Range;

pub(super) struct Link {
    pub range: Range<usize>,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLink {
    pub range: Range<usize>,
    pub text: String,
    pub target: String,
    pub is_answered: bool,
}

pub(super) struct Words {
    pub text: String,
    pub links: Vec<Link>,
    pub covered: Vec<Range<usize>>,
}

impl Words {
    pub fn told(self) -> String {
        if self.covered.is_empty() {
            return self.text;
        }
        let units: Vec<u16> = self.text.encode_utf16().collect();
        told(&units, 0..units.len(), &self.covered)
    }
}

fn told(units: &[u16], range: Range<usize>, covered: &[Range<usize>]) -> String {
    if covered.is_empty() {
        return String::from_utf16_lossy(&units[range]);
    }
    let (mut words, mut at, mut marked) = (Vec::with_capacity(range.len()), range.start, false);
    for hidden in covered {
        let (start, end) = (hidden.start.clamp(at, range.end), hidden.end.min(range.end));
        if start < end {
            words.extend_from_slice(&units[at..start]);
            if start > at || !marked {
                words.push(0xfffc);
            }
            (at, marked) = (end, true);
        }
    }
    words.extend_from_slice(&units[at..range.end]);
    String::from_utf16_lossy(&words)
}

pub fn is_covered(range: &Range<usize>, covered: &[Range<usize>]) -> bool {
    let reached = covered.iter().fold(range.start, |at, hidden| if hidden.start <= at { at.max(hidden.end) } else { at });
    !range.is_empty() && reached >= range.end
}

fn covered(page: &PageLayout, e: u32, values: Values<'_>, spans: Value) -> Result<Vec<Range<usize>>> {
    if !page.covers_words(e) || page.is_uncovered(e) {
        return Ok(Vec::new());
    }
    let (_, covered, _) = Hidden::read(values, Value::Null, String::new(), spans, || false)?.into_parts();
    Ok(covered.into_iter().map(|range| range.start as usize..range.end as usize).collect())
}

fn offered(page: &PageLayout, e: u32, values: Values<'_>, spans: Value) -> Result<(Vec<Link>, Vec<Range<usize>>)> {
    let covered = covered(page, e, values, spans)?;
    let mut links = inline_links(values, spans)?;
    if !covered.is_empty() {
        links.retain(|link| !is_covered(&link.range, &covered));
    }
    Ok((links, covered))
}

struct Run {
    range: Range<usize>,
    attributes: Value,
}

fn runs(values: Values<'_>, spans: Value) -> Result<Vec<Run>> {
    let mut runs = Vec::new();
    match spans {
        Value::Spans(id) => {
            for run in values.spans(id)?.runs {
                let start = run.location as usize;
                runs.push(Run { range: start..start + run.length as usize, attributes: run.attributes });
            }
        }
        spans => {
            let mut at = 0;
            for &item in items(values, spans)? {
                let words = match item {
                    Value::Record(_) => named(values, item, "text")?.unwrap_or(Value::Null),
                    other => other,
                };
                let end = at + values.text(words)?.encode_utf16().count();
                runs.push(Run { range: at..end, attributes: item });
                at = end;
            }
        }
    }
    Ok(runs)
}

fn word(values: Values<'_>, record: Value, name: &str) -> Result<String> {
    named(values, record, name)?.map_or(Ok(String::new()), |value| values.text(value))
}

pub(super) fn read(session: &Session<'_>, page: &PageLayout, e: u32) -> Result<Words> {
    styled(session, page, page.instance_of(e), |text, spans, values| {
        let (mut links, covered) = offered(page, e, values, spans)?;
        if links.len() == 1 {
            for [_, target, _] in headers(values, spans)? {
                links.push(Link { range: 0..0, target });
            }
        }
        Ok(Words { text, links, covered })
    })
}

fn inline_links(values: Values<'_>, spans: Value) -> Result<Vec<Link>> {
    let is_parsed = matches!(spans, Value::Spans(_));
    let mut links: Vec<Link> = Vec::new();
    for Run { range, attributes } in runs(values, spans)? {
        let Some(target) = named(values, attributes, "link")?.filter(|target| *target != Value::Null) else { continue };
        let target = values.text(target)?;
        if range.is_empty() || target.is_empty() && !is_parsed {
            continue;
        }
        match links.last_mut() {
            Some(last) if last.range.end == range.start && last.target == target => last.range.end = range.end,
            _ => links.push(Link { range, target }),
        }
    }
    Ok(links)
}

fn headers(values: Values<'_>, spans: Value) -> Result<Vec<[String; 3]>> {
    let mut headers: Vec<[String; 3]> = Vec::new();
    for Run { range, attributes } in runs(values, spans)? {
        let Some(quote) = named(values, attributes, "quote")?.filter(|_| !range.is_empty()) else { continue };
        let header = [word(values, quote, "header")?, word(values, quote, "link")?, word(values, quote, "id")?];
        if !header[0].is_empty() && !header[1].is_empty() && headers.last() != Some(&header) {
            headers.push(header);
        }
    }
    Ok(headers)
}

fn styled<T>(
    session: &Session<'_>,
    page: &PageLayout,
    instance: u32,
    read: impl FnOnce(String, Value, Values<'_>) -> Result<T>,
) -> Result<T> {
    let (properties, values) = (properties(session, instance)?, session.values());
    let (mut text, spans) = page.content(session, instance)?;
    let source = properties.iter().rev().find(|p| {
        p.action.is_none() && matches!(p.key, key::TEXT | key::BINDING | key::SPANS)
    });
    if spans != Value::Null && source.is_none_or(|p| p.key != key::SPANS) {
        text = plain_text(values, spans)?;
    }
    let is_text = Kind::from_code(session.instances()[instance as usize].kind) == Some(Kind::Text);
    let markdown = last(properties, key::MARKDOWN).filter(|p| is_text && p.action.is_none());
    values.with_markdown_runs(markdown.map_or(Value::Null, |p| p.value), text, spans, || session.protected_ancestor(instance), read)?
}

pub(crate) fn answers_pointer(session: &Session<'_>, page: &PageLayout, instance: u32) -> Result<bool> {
    styled(session, page, instance, |_, spans, values| {
        for run in runs(values, spans)? {
            for name in ["action", "spoiler", "host"] {
                if let Some(value) = named(values, run.attributes, name)? && values.truth(value)? {
                    return Ok(true);
                }
            }
        }
        holds_links(values, spans)
    })
}

fn holds_links(values: Values<'_>, spans: Value) -> Result<bool> {
    Ok(!inline_links(values, spans)?.is_empty() || !headers(values, spans)?.is_empty())
}

pub fn has_links(session: &Session<'_>, page: &PageLayout, instance: u32) -> Result<bool> {
    let Some(e) = page.element(instance as usize) else { return Ok(false) };
    styled(session, page, instance, |_, spans, values| {
        Ok(!offered(page, e, values, spans)?.0.is_empty() || !headers(values, spans)?.is_empty())
    })
}

pub fn text_links(session: &Session<'_>, page: &PageLayout, node: &AccessNode) -> Result<Vec<TextLink>> {
    let kind = Kind::from_code(session.instances()[node.instance as usize].kind);
    if kind != Some(Kind::Text) {
        return Ok(Vec::new());
    }
    Ok(linked_text(session, page, node)?.1)
}

pub fn is_shown_link(
    session: &Session<'_>,
    instance: u32,
    text: &str,
    links: &[(Range<usize>, String)],
    covered: &[Range<usize>],
) -> Result<bool> {
    let [(range, _)] = links else { return Ok(false) };
    Ok(!acts(session, instance, key::ON_TAP)? && is_single_link(text, range, covered))
}

pub fn shown_rows(
    session: &Session<'_>,
    instance: u32,
    text: &str,
    links: &[(Range<usize>, String)],
    covered: &[Range<usize>],
) -> Result<Vec<(String, String, Range<usize>)>> {
    if is_shown_link(session, instance, text, links, covered)? {
        return Ok(Vec::new());
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let titled = |(range, target): &(Range<usize>, String)| {
        units.get(range.clone())?;
        Some((told(&units, range.clone(), covered), target.clone(), range.clone()))
    };
    Ok(links.iter().filter_map(titled).collect())
}

pub(super) fn linked_text(
    session: &Session<'_>,
    page: &PageLayout,
    node: &AccessNode,
) -> Result<(String, Vec<TextLink>)> {
    let (text, headers, (links, covered)) = styled(session, page, node.instance, |text, spans, values| {
        Ok((text, headers(values, spans)?, offered(page, node.element, values, spans)?))
    })?;
    if headers.is_empty() && links.is_empty() {
        return Ok((text, Vec::new()));
    }
    let units: Vec<u16> = if links.is_empty() {
        Vec::new()
    } else {
        text.encode_utf16().collect()
    };
    let is_answered = answers_link(session, node.instance)?;
    let headers = headers.into_iter().map(|[text, target, _]| TextLink { range: 0..0, text, target, is_answered });
    let links = links.into_iter().filter_map(|Link { range, target }| {
        units.get(range.clone())?;
        let text = told(&units, range.clone(), &covered);
        Some(TextLink { range, text, target, is_answered })
    });
    Ok((text, headers.chain(links).collect()))
}
