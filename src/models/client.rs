use laravel::model::{BelongsTo, Changes, Draft, Faker, HasMany, Hooks, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{EntityType, Ip, Lifecycle, Relation, RelationType, address_scope};

#[model(hooks)]
#[derive(Deserialize)]
pub struct Client {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub contact_pic: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many]
    pub projects: HasMany<Project>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Client: name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct Project {
    pub id: u64,
    #[default]
    pub slug: String,
    pub client_id: u64,
    pub name: String,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub client: BelongsTo<Client>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

impl Hooks for Project {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        if draft.get(Project::slug).is_none() {
            let name = draft.get(Project::name).cloned().unwrap_or_default();
            draft.set(Project::slug, EntityType::Project.unique_slug(&name).await?);
        }

        Ok(())
    }

    /// The addresses of a project move along to its new client, where each of them has to be unique too. They
    /// are put there once the change is recorded.
    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        if !changes.has(Project::client_id) {
            return Ok(());
        }

        let ids: Vec<u64> = Relation::query()
            .filter(Relation::rel_type.eq(RelationType::BelongsToProject) & Relation::from_type.eq(EntityType::Ip))
            .filter(Relation::to_type.eq(EntityType::Project) & Relation::to_id.eq(self.id))
            .pluck(Relation::from_id)
            .await?;

        for ip in Ip::query().filter(Ip::id.is_in(ids)).get().await? {
            let place = address_scope(&ip.address, ip.network_id, Ip::client_of(ip.id, Some(self)).await?);
            Ip::refuse_taken(Some(ip.id), &ip.address, place, "client_id").await?;
        }

        Ok(())
    }
}

#[factory(Client)]
pub struct ClientFactory;

impl ClientFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Client> {
        create!(Client { name: fake.company() })
    }
}

#[factory(Project)]
pub struct ProjectFactory;

impl ProjectFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Project> {
        create!(Project {
            client: Client::factory(),
            name: fake.unique().slug(),
        })
    }
}
