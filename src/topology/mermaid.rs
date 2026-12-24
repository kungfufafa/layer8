use std::collections::HashSet;

use crate::topology::{Items, TopologyItem, TopologyKind, TopologyModel};

/// Writes a map down as a Mermaid architecture diagram.
pub fn to_mermaid(model: &TopologyModel) -> String {
    let filled: HashSet<&str> = model
        .items
        .iter()
        .filter_map(|item| item.parent_id.as_deref())
        .collect();
    let is_filled = |item: &TopologyItem| filled.contains(item.id.as_str());

    let known = Items::of(model);
    let mut groups: Vec<_> = model.items.iter().filter(|item| is_filled(item)).collect();
    groups.sort_by_key(|group| known.ancestors(&group.id).count());

    // Lines can only be drawn between services, so a group that shows nothing inside is one too...
    let services = model.items.iter().filter(|item| !is_filled(item));

    let mut lines = vec!["architecture-beta".to_owned()];
    lines.extend(groups.into_iter().map(|group| declare("group", group)));
    lines.extend(services.map(|service| declare("service", service)));

    for edge in &model.edges {
        if let (Some(source), Some(target)) = (
            end_at(model, &filled, &edge.source),
            end_at(model, &filled, &edge.target),
        ) {
            let arrow = if edge.is_request() { "-->" } else { "--" };
            let line = format!("    {source}:R {arrow} L:{target}");

            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }

    lines.join("\n") + "\n"
}

fn declare(keyword: &str, item: &TopologyItem) -> String {
    // Mermaid reads titles as Markdown, in which the star of a wildcard would start italics.
    let title = item.title.replace('[', "(").replace(']', ")").replace('*', r"\*");
    let mut line = format!("    {keyword} {}({})[{title}]", safe_id(&item.id), icon(item.kind));

    if let Some(parent) = &item.parent_id {
        line += &format!(" in {}", safe_id(parent));
    }

    line
}

/// Where a line ends. The edge of a group is written as one of the services in it.
fn end_at(model: &TopologyModel, filled: &HashSet<&str>, id: &str) -> Option<String> {
    if !filled.contains(id) {
        return Some(safe_id(id));
    }

    let mut services = model.items.iter().filter(|item| !filled.contains(item.id.as_str()));
    let inside = services.find(|item| item.parent_id.as_deref() == Some(id))?;

    Some(format!("{}{{group}}", safe_id(&inside.id)))
}

fn safe_id(id: &str) -> String {
    id.chars()
        .map(|character| match character {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '_' => character,
            _ => '_',
        })
        .collect()
}

fn icon(kind: TopologyKind) -> &'static str {
    match kind {
        TopologyKind::Internet | TopologyKind::Dns => "internet",
        TopologyKind::Database | TopologyKind::Cache => "database",
        TopologyKind::Storage => "disk",
        TopologyKind::Isp
        | TopologyKind::Lan
        | TopologyKind::Cloud
        | TopologyKind::Platform
        | TopologyKind::External => "cloud",
        _ => "server",
    }
}
