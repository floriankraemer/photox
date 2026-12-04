//! Lucide (ISC) icons from `third_party/lucide`, embedded as SVG and tinted when painted.
//! The loaders installed with `egui_extras::install_image_loaders` rasterise them at the needed size.

use egui::{Color32, Image, Rect, Ui, load::Bytes};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    FolderOpen,
    ChevronLeft,
    ChevronRight,
    RotateCcw,
    RotateCw,
    Save,
    Scaling,
    ZoomOut,
    Scan,
    Square,
    ZoomIn,
    PanelBottom,
    Maximize,
    Settings,
}

impl Icon {
    const ALL: [Icon; 14] = [
        Icon::FolderOpen,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::RotateCcw,
        Icon::RotateCw,
        Icon::Save,
        Icon::Scaling,
        Icon::ZoomOut,
        Icon::Scan,
        Icon::Square,
        Icon::ZoomIn,
        Icon::PanelBottom,
        Icon::Maximize,
        Icon::Settings,
    ];

    /// The SVG source and the image URI it is cached under.
    fn asset(self) -> (&'static str, &'static str) {
        match self {
            Icon::FolderOpen => (
                "bytes://lucide-folder-open.svg",
                include_str!("../../../third_party/lucide/folder-open.svg"),
            ),
            Icon::ChevronLeft => (
                "bytes://lucide-chevron-left.svg",
                include_str!("../../../third_party/lucide/chevron-left.svg"),
            ),
            Icon::ChevronRight => (
                "bytes://lucide-chevron-right.svg",
                include_str!("../../../third_party/lucide/chevron-right.svg"),
            ),
            Icon::RotateCcw => (
                "bytes://lucide-rotate-ccw.svg",
                include_str!("../../../third_party/lucide/rotate-ccw.svg"),
            ),
            Icon::RotateCw => (
                "bytes://lucide-rotate-cw.svg",
                include_str!("../../../third_party/lucide/rotate-cw.svg"),
            ),
            Icon::Save => (
                "bytes://lucide-save.svg",
                include_str!("../../../third_party/lucide/save.svg"),
            ),
            Icon::Scaling => (
                "bytes://lucide-scaling.svg",
                include_str!("../../../third_party/lucide/scaling.svg"),
            ),
            Icon::ZoomOut => (
                "bytes://lucide-zoom-out.svg",
                include_str!("../../../third_party/lucide/zoom-out.svg"),
            ),
            Icon::Scan => (
                "bytes://lucide-scan.svg",
                include_str!("../../../third_party/lucide/scan.svg"),
            ),
            Icon::Square => (
                "bytes://lucide-square.svg",
                include_str!("../../../third_party/lucide/square.svg"),
            ),
            Icon::ZoomIn => (
                "bytes://lucide-zoom-in.svg",
                include_str!("../../../third_party/lucide/zoom-in.svg"),
            ),
            Icon::PanelBottom => (
                "bytes://lucide-panel-bottom.svg",
                include_str!("../../../third_party/lucide/panel-bottom.svg"),
            ),
            Icon::Maximize => (
                "bytes://lucide-maximize.svg",
                include_str!("../../../third_party/lucide/maximize.svg"),
            ),
            Icon::Settings => (
                "bytes://lucide-settings.svg",
                include_str!("../../../third_party/lucide/settings.svg"),
            ),
        }
    }
}

/// Every icon rendered white, so a tint gives it any color. Built once.
fn white(icon: Icon) -> Arc<[u8]> {
    static WHITE: OnceLock<Vec<Arc<[u8]>>> = OnceLock::new();
    let all = WHITE.get_or_init(|| {
        Icon::ALL
            .iter()
            .map(|i| Arc::from(i.asset().1.replace("currentColor", "#fff").into_bytes()))
            .collect()
    });
    all[Icon::ALL.iter().position(|i| *i == icon).unwrap_or(0)].clone()
}

/// Paints `icon` filling `rect` in `color`.
pub fn paint(ui: &Ui, rect: Rect, icon: Icon, color: Color32) {
    let uri = icon.asset().0;
    Image::from_bytes(uri, Bytes::Shared(white(icon)))
        .tint(color)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_an_svg_with_a_unique_uri() {
        let mut uris: Vec<&str> = Icon::ALL.iter().map(|i| i.asset().0).collect();
        for i in Icon::ALL {
            assert!(i.asset().1.contains("<svg"), "{i:?}");
            assert!(white(i).starts_with(b"<svg"));
        }
        uris.sort_unstable();
        uris.dedup();
        assert_eq!(uris.len(), Icon::ALL.len());
    }

    #[test]
    fn white_icons_have_no_current_color() {
        for i in Icon::ALL {
            let text = String::from_utf8(white(i).to_vec()).unwrap();
            assert!(!text.contains("currentColor"), "{i:?}");
        }
    }
}
