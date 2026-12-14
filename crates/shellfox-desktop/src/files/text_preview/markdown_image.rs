use crate::files::{
    DocumentBackend,
    preview::{MAX_DECODED_BYTES, decode_frame},
};
use gpui::{Context, Entity, Render, RenderImage, StyledImage, Window, div, img, prelude::*};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

/// Per-document limits. The image count matches HTML previews' asset limit.
const MAX_IMAGES: usize = 100;
const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const PARALLEL_LOADS: usize = 2;

/// The images of one Markdown document, keyed by source and alt text.
#[derive(Default)]
pub(super) struct Images {
    entries: HashMap<(String, String), Entity<MarkdownImage>>,
    budget: Arc<Budget>,
}

impl Images {
    pub fn get_or_load(
        &mut self,
        backend: &DocumentBackend,
        path: &str,
        source: String,
        alt: String,
        cx: &mut gpui::App,
    ) -> Entity<MarkdownImage> {
        let key = (source, alt);
        if let Some(image) = self.entries.get(&key) {
            return image.clone();
        }
        let (source, alt) = key.clone();
        let admitted = self.budget.admit();
        let image = MarkdownImage::new(
            if admitted {
                State::Loading
            } else {
                State::Failed
            },
            alt,
            cx,
        );
        if admitted {
            MarkdownImage::load(
                &image,
                backend.clone(),
                path.to_owned(),
                source,
                self.budget.clone(),
                cx,
            );
        }
        self.entries.insert(key, image.clone());
        image
    }
}

/// Bounds the reads in flight and the bytes kept for one document.
struct Budget {
    loads: tokio::sync::Semaphore,
    used: Mutex<Used>,
}

#[derive(Default)]
struct Used {
    images: usize,
    source: usize,
    decoded: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            loads: tokio::sync::Semaphore::new(PARALLEL_LOADS),
            used: Mutex::default(),
        }
    }
}

impl Budget {
    fn used(&self) -> std::sync::MutexGuard<'_, Used> {
        self.used.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Admits one more distinct image, up to MAX_IMAGES.
    fn admit(&self) -> bool {
        let mut used = self.used();
        let fits = used.images < MAX_IMAGES;
        used.images += usize::from(fits);
        fits
    }

    /// Reserves `source` read bytes and `decoded` frame bytes, or refuses both.
    fn charge(&self, source: usize, decoded: u64) -> bool {
        let mut used = self.used();
        let source = used.source.saturating_add(source);
        let decoded = used.decoded.saturating_add(decoded);
        let fits = source <= MAX_SOURCE_BYTES && decoded <= MAX_DECODED_BYTES;
        if fits {
            used.source = source;
            used.decoded = decoded;
        }
        fits
    }
}

pub(super) struct MarkdownImage {
    status: State,
    alt: String,
    cancel: shellfox_files::EditorCancellation,
}
enum State {
    Loading,
    Failed,
    Ready(Arc<RenderImage>),
}

impl MarkdownImage {
    fn new(status: State, alt: String, cx: &mut gpui::App) -> Entity<Self> {
        cx.new(|_| Self {
            status,
            alt,
            cancel: Default::default(),
        })
    }

    fn load(
        image: &Entity<Self>,
        backend: DocumentBackend,
        path: String,
        asset: String,
        budget: Arc<Budget>,
        cx: &mut gpui::App,
    ) {
        let worker = image.read(cx).cancel.clone();
        let task = cx.background_executor().spawn(async move {
            let _load = budget.loads.acquire().await.ok()?;
            if worker.is_cancelled() {
                return None;
            }
            let value = backend.read_asset(&path, asset, worker).await.ok()?;
            backend.check_current().ok()?;
            let frame = if value.mime_type == "image/svg+xml" {
                super::svg::rasterize(std::str::from_utf8(&value.bytes).ok()?).ok()?
            } else {
                decode_frame(&value.mime_type, &value.bytes)?
            };
            let decoded = frame.as_bytes(0).map_or(0, <[u8]>::len) as u64;
            budget.charge(value.bytes.len(), decoded).then_some(frame)
        });
        let view = image.downgrade();
        cx.spawn(async move |cx| {
            let image = task.await;
            let _ = view.update(cx, |view, cx| {
                view.status = image.map_or(State::Failed, State::Ready);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Drop for MarkdownImage {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Render for MarkdownImage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let failed = format!("Image unavailable: {}", self.alt);
        match &self.status {
            State::Loading => div().child("Loading image…").into_any_element(),
            State::Failed => div().child(failed).into_any_element(),
            State::Ready(image) => img(image.clone())
                .max_w_full()
                .with_fallback(move || div().child(failed.clone()).into_any_element())
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_admits_a_bounded_number_of_images() {
        let budget = Budget::default();
        assert!((0..MAX_IMAGES).all(|_| budget.admit()));
        assert!(!budget.admit());
        assert_eq!(budget.loads.available_permits(), PARALLEL_LOADS);
    }

    #[test]
    fn budget_refuses_bytes_beyond_the_document_limits() {
        let budget = Budget::default();
        assert!(budget.charge(MAX_SOURCE_BYTES - 1, MAX_DECODED_BYTES / 2));
        assert!(!budget.charge(2, 0));
        assert!(!budget.charge(0, MAX_DECODED_BYTES / 2 + 1));
        assert!(budget.charge(1, MAX_DECODED_BYTES / 2));
        assert!(!budget.charge(0, 1));
    }
}
