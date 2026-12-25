use laravel::prelude::*;

use crate::actions::undo_zone_edit;
use crate::http::inventory::toast;
use crate::models::ZoneEdit;

pub async fn store(edit: ZoneEdit) -> laravel::Result<Redirect> {
    toast(&Box::pin(undo_zone_edit(edit)).await?)
}
