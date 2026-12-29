use std::sync::atomic::{AtomicU64, Ordering};

use laravel::http::{Next, middleware};
use laravel::prelude::*;

static ANSWERS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Counts what this process answered, by the first digit of the status, for `/metrics`.
#[middleware]
pub async fn count_requests(request: Request, next: Next) -> laravel::Result<Response> {
    let response = next.run(request).await;
    let class = usize::from(response.status().as_u16() / 100);

    if let Some(count) = class.checked_sub(1).and_then(|index| ANSWERS.get(index)) {
        count.fetch_add(1, Ordering::Relaxed);
    }

    Ok(response)
}

/// How many answers began with 1, 2, 3, 4, and 5, since this process started.
pub fn answers_by_class() -> [u64; 5] {
    ANSWERS.each_ref().map(|count| count.load(Ordering::Relaxed))
}
