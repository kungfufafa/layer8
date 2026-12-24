use laravel::lang;
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::time::civil::Date;

use crate::actions::relate;
use crate::models::{BillingCycle, Domain, EntityKey, EntityType, Relation, RelationType, ServiceKind, Subscription};
use crate::rules::WebAddress;
use crate::support::urls;

/// When and where a domain is renewed, which is kept in the domain's subscription.
#[laravel::input]
#[derive(Default)]
pub struct Renewal {
    /// When the domain was registered.
    starts_on: Option<Date>,
    expires_on: Option<Date>,
    auto_renew: Option<bool>,
    #[validate(max_length(2000), WebAddress, label = "renewal link")]
    renewal_url: Option<String>,
    #[validate(min_value(0), label = "price")]
    price: Option<Decimal>,
}

impl Renewal {
    fn is_blank(&self) -> bool {
        self.starts_on.is_none()
            && self.expires_on.is_none()
            && self.auto_renew.is_none()
            && self.renewal_url.is_none()
            && self.price.is_none()
    }
}

pub async fn renew_domain(domain: &Domain, renewal: &Renewal, registrar: Option<EntityKey>) -> laravel::Result<()> {
    let renewal_url = renewal.renewal_url.as_deref().and_then(urls::clean);
    let provider_id = registrar.map(|provider| provider.id);

    if let Some(mut subscription) = subscription_of(domain).await? {
        return update!(subscription {
            provider_id: provider_id.or(subscription.provider_id),
            starts_on: renewal.starts_on,
            expires_on: renewal.expires_on,
            auto_renew: renewal.auto_renew,
            renewal_url,
            price: renewal.price.clone(),
        })
        .await;
    }

    if renewal.is_blank() {
        return Ok(());
    }

    let subscription = create!(Subscription {
        provider_id,
        service_kind: ServiceKind::Domain,
        plan_name: lang::get!("Domain :name", name = domain.name),
        billing_cycle: BillingCycle::Yearly,
        starts_on: renewal.starts_on,
        expires_on: renewal.expires_on,
        auto_renew: renewal.auto_renew,
        renewal_url,
        price: renewal.price.clone(),
    })
    .await?;

    relate(&subscription, RelationType::Covers, domain).await?;

    Ok(())
}

/// Changes only when a domain expires, and keeps the other terms. Returns the domain's subscription
/// if it had to be added.
pub async fn set_domain_expiry(
    domain: &Domain,
    expires_on: Date,
    registrar: EntityKey,
) -> laravel::Result<Option<EntityKey>> {
    if let Some(mut subscription) = subscription_of(domain).await? {
        update!(subscription { expires_on }).await?;

        return Ok(None);
    }

    let renewal = Renewal {
        expires_on: Some(expires_on),
        ..Renewal::default()
    };

    renew_domain(domain, &renewal, Some(registrar)).await?;

    Ok(subscription_of(domain).await?.as_ref().map(EntityKey::from))
}

async fn subscription_of(domain: &Domain) -> laravel::Result<Option<Subscription>> {
    let covering = Relation::query()
        .filter(Relation::rel_type.eq(RelationType::Covers))
        .filter(Relation::to_type.eq(EntityType::Domain) & Relation::to_id.eq(domain.id))
        .pluck(Relation::from_id)
        .await?;

    Subscription::query()
        .filter(Subscription::id.is_in(covering))
        .filter(Subscription::service_kind.eq(ServiceKind::Domain))
        .order_by(Subscription::id)
        .first()
        .await
}
