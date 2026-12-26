use laravel::context;
use laravel::db::{self, col, values};
use laravel::lang;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::relate::{relate_unsettled, wait_for_other_hosts};
use crate::graph::unseen;
use crate::models::{
    EntityKey, EntityType, FieldMeta, FieldState, Lifecycle, PolicyAttachment, Relation, RelationType,
};

/// What can be recorded about every kind of entity.
#[laravel::input]
pub struct Details {
    lifecycle: Lifecycle,
    #[validate(max_length(255))]
    tags: Option<String>,
    #[validate(max_length(5000))]
    notes: Option<String>,
    #[serde(default)]
    #[validate(max_items(20))]
    links: Vec<Links>,
    #[serde(default)]
    #[validate(max_items(50), each(max_length(50), alpha_dash))]
    not_applicable: Vec<String>,
}

/// All relations of one type that start at an entity.
#[laravel::input]
pub struct Links {
    pub rel_type: RelationType,
    #[serde(default)]
    #[validate(max_items(200))]
    pub targets: Vec<LinkTarget>,
}

#[laravel::input]
pub struct LinkTarget {
    pub entity_type: EntityType,
    pub id: u64,
    #[validate(min_value(0), max_value(100), label = "share")]
    pub share_pct: Option<Decimal>,
    #[validate(one_of(["hard"]))]
    pub strength: Option<String>,
    #[validate(max_length(2000), crate::rules::WebAddress, label = "DNS link")]
    pub dns_url: Option<String>,
}

impl Details {
    pub fn target(&self, rel_type: RelationType) -> Option<EntityKey> {
        self.targets(rel_type)?.first().copied()
    }

    /// What the links of one type lead to, or `None` when those links aren't given.
    pub fn targets(&self, rel_type: RelationType) -> Option<Vec<EntityKey>> {
        let links = self.links.iter().find(|links| links.rel_type == rel_type)?;

        Some(links.targets.iter().map(LinkTarget::key).collect())
    }
}

impl LinkTarget {
    fn key(&self) -> EntityKey {
        self.entity_type.key(self.id)
    }
}

pub async fn describe(entity: EntityKey, details: &Details) -> laravel::Result<()> {
    // Before the first link is written, whichever kind of link comes first...
    if details.links.iter().any(|links| links.rel_type == RelationType::RunsOn) {
        wait_for_other_hosts(entity, RelationType::RunsOn).await?;
    }

    db::table(entity.entity_type.table())
        .filter(col("id").eq(entity.id))
        .update(values! {
            lifecycle: details.lifecycle,
            tags: details.tags.as_deref().unwrap_or_default(),
            notes: details.notes.as_deref().unwrap_or_default(),
        })
        .await?;

    for links in &details.links {
        reject_partial_split(links)?;
        link(entity, links).await?;
    }

    mark_not_applicable(entity, &details.not_applicable).await?;

    Ok(())
}

fn reject_partial_split(links: &Links) -> laravel::Result<()> {
    let shares: Vec<_> = links
        .targets
        .iter()
        .filter_map(|target| target.share_pct.clone())
        .collect();

    if shares.is_empty() {
        return Ok(());
    }

    let total: Decimal = shares.iter().sum();

    if shares.len() < links.targets.len() {
        invalid!(share_pct => lang::get!("Fill in the share of every project, or leave them all blank."));
    }

    if total != Decimal::from(100) {
        invalid!(share_pct => lang::get!("The shares must add up to 100%, not :total%.", total = total.to_string()));
    }

    Ok(())
}

pub(crate) async fn link(entity: EntityKey, links: &Links) -> laravel::Result<()> {
    wait_for_other_hosts(entity, links.rel_type).await?;

    let relations = Relation::query()
        .filter(Relation::rel_type.eq(links.rel_type))
        .filter(Relation::from_type.eq(entity.entity_type) & Relation::from_id.eq(entity.id))
        .get()
        .await?;
    // Someone with limits isn't shown the links to other clients' items, so they can't keep them...
    let unseen = unseen(relations.iter().map(Relation::to_key)).await?;

    for relation in relations {
        if !links.targets.iter().any(|target| target.key() == relation.to_key()) && !unseen.contains(&relation.to_key())
        {
            relation.delete().await?;
        }
    }

    for target in &links.targets {
        let mut relation = relate_unsettled(entity, links.rel_type, target.key()).await?;
        let mut fields = relation.fields.as_object().cloned().unwrap_or_default();

        for (name, value) in [
            ("share_pct", target.share_pct.as_ref().map(|share| json!(share))),
            ("strength", target.strength.as_ref().map(|strength| json!(strength))),
            (
                "dns_url",
                target
                    .dns_url
                    .as_deref()
                    .and_then(crate::support::urls::clean)
                    .map(Value::from),
            ),
        ] {
            match value {
                Some(value) => fields.insert(name.to_owned(), value),
                None => fields.remove(name),
            };
        }

        update!(relation {
            fields: Value::from(fields)
        })
        .await?;
    }

    Ok(())
}

/// Lets a policy protect these targets instead of what it protected. What someone with limits doesn't
/// see stays protected, since they can't choose it.
pub async fn protect(policy: u64, targets: &[EntityKey]) -> laravel::Result<()> {
    let attachments = PolicyAttachment::query()
        .filter(PolicyAttachment::policy_id.eq(policy))
        .get()
        .await?;
    let unseen = unseen(attachments.iter().map(PolicyAttachment::target_key)).await?;
    let dropped: Vec<u64> = attachments
        .iter()
        .filter(|attachment| !unseen.contains(&attachment.target_key()))
        .map(|attachment| attachment.id)
        .collect();
    PolicyAttachment::query()
        .filter(PolicyAttachment::id.is_in(dropped))
        .delete()
        .await?;

    for target in targets {
        PolicyAttachment::first_or_create(
            PolicyAttachment::policy_id.eq(policy)
                & PolicyAttachment::target_type.eq(target.entity_type)
                & PolicyAttachment::target_id.eq(target.id),
            create!(PolicyAttachment { .. }),
        )
        .await?;
    }

    Ok(())
}

pub(crate) async fn mark_not_applicable(entity: EntityKey, fields: &[String]) -> laravel::Result<()> {
    let marks = FieldMeta::entity_type.eq(entity.entity_type)
        & FieldMeta::entity_id.eq(entity.id)
        & FieldMeta::state.eq(FieldState::NotApplicable);

    FieldMeta::query()
        .filter(marks.clone())
        .filter(FieldMeta::field_name.is_not_in(fields))
        .delete()
        .await?;

    let marked = FieldMeta::query().filter(marks).pluck(FieldMeta::field_name).await?;

    for field in fields.iter().filter(|field| !marked.contains(field)) {
        FieldMeta::update_or_create(
            FieldMeta::entity_type.eq(entity.entity_type)
                & FieldMeta::entity_id.eq(entity.id)
                & FieldMeta::field_group.eq("general")
                & FieldMeta::field_name.eq(field),
            create!(FieldMeta {
                state: FieldState::NotApplicable,
                source: context::get_hidden::<String>("author").unwrap_or_default(),
                last_verified: laravel::now().date(),
                ..
            }),
        )
        .await?;
    }

    Ok(())
}
