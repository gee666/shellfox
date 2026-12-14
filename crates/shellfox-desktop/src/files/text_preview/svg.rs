use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{
        ImageHrefResolver, Options, Tree,
        roxmltree::{Document, Node, ParsingOptions},
    },
};
use std::sync::{Arc, OnceLock};

/// Bounds parse and render work, counting each `<use>` as a copy of its target.
const MAX_NODES: u64 = 200_000;
const MAX_EDGE: f32 = 4096.;

/// Slow for hostile input: call it from a background task.
pub(super) fn rasterize(text: &str) -> Result<Arc<RenderImage>> {
    // An SVG opened as an image has no network or local-file access in Electron.
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    let options = Options {
        fontdb: FONTS
            .get_or_init(|| {
                let mut fonts = resvg::usvg::fontdb::Database::new();
                fonts.load_system_fonts();
                Arc::new(fonts)
            })
            .clone(),
        image_href_resolver: ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: ImageHrefResolver::default_data_resolver(),
        },
        ..Options::default()
    };
    let xml = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES as u32,
    };
    let document = Document::parse_with_options(text, xml).context("Could not display image.")?;
    ensure!(
        expanded_nodes_within_limit(&document),
        "Could not display image."
    );
    let tree = Tree::from_xmltree(&document, &options).context("Could not display image.")?;
    let size = tree.size();
    let scale = (MAX_EDGE / size.width().max(size.height())).min(1.);
    let width = (scale * size.width()).ceil() as u32;
    let height = (scale * size.height()).ceil() as u32;
    ensure!(width > 0 && height > 0, "Could not display image.");
    let mut bitmap = Pixmap::new(width, height).context("Could not display image.")?;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut bitmap.as_mut(),
    );
    let pixels = bitmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    let image =
        image::RgbaImage::from_raw(width, height, pixels).context("Could not display image.")?;
    Ok(crate::files::preview::render_frame(image))
}

/// usvg copies the target of every `<use>`, so nested references grow
/// exponentially while the source stays small. Weigh each node as itself plus
/// its children plus its reference target, and refuse cycles.
fn expanded_nodes_within_limit(document: &Document) -> bool {
    let ids: std::collections::HashMap<&str, Node> = document
        .descendants()
        .filter_map(|node| Some((node.attribute("id")?, node)))
        .collect();
    let target = |node: Node| {
        if !node.has_tag_name("use") {
            return None;
        }
        let href = node
            .attribute(("http://www.w3.org/1999/xlink", "href"))
            .or_else(|| node.attribute("href"))?;
        ids.get(href.strip_prefix('#')?).copied()
    };
    let count = document.descendants().count();
    let mut weight = vec![None::<u64>; count];
    let mut active = vec![false; count];
    let mut stack = vec![(document.root(), false)];
    while let Some((node, expanded)) = stack.pop() {
        let index = node.id().get_usize();
        let dependencies = node.children().chain(target(node));
        if expanded {
            let total = dependencies.fold(1u64, |total, child| {
                total.saturating_add(weight[child.id().get_usize()].unwrap_or(0))
            });
            if total > MAX_NODES {
                return false;
            }
            weight[index] = Some(total);
            active[index] = false;
        } else if weight[index].is_none() {
            if active[index] {
                return false;
            }
            active[index] = true;
            stack.push((node, true));
            stack.extend(
                dependencies
                    .filter(|child| weight[child.id().get_usize()].is_none())
                    .map(|child| (child, false)),
            );
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scaled_raster_and_invalid_input() {
        let img = rasterize(r##"<svg xmlns="http://www.w3.org/2000/svg" width="9000" height="4500"><rect width="9000" height="4500" fill="#fa8072"/></svg>"##).unwrap();
        assert_eq!((img.size(0).width.0, img.size(0).height.0), (4096, 2048));
        assert_eq!(&img.as_bytes(0).unwrap()[..4], [0x72, 0x80, 0xfa, 255]);
        assert!(rasterize("<html/>").is_err());
    }

    #[test]
    fn refuses_exponential_use_expansion_and_reference_cycles() {
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><defs><rect id="l0" width="1" height="1"/>"#,
        );
        for level in 1..=24 {
            let previous = level - 1;
            svg += &format!(
                r##"<g id="l{level}"><use xlink:href="#l{previous}"/><use href="#l{previous}"/></g>"##
            );
        }
        svg += r##"</defs><use href="#l24"/></svg>"##;
        assert!(rasterize(&svg).is_err());
        let cycle = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><g id="a"><g><use href="#a"/></g></g></svg>"##;
        assert!(rasterize(cycle).is_err());
        let shared = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect id="r" width="1" height="1"/><use href="#r"/><use href="#r"/></svg>"##;
        assert!(rasterize(shared).is_ok());
    }
}
