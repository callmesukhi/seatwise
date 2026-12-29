//! Figma products and the People CSV activity columns that describe them.

use std::fmt;

/// A Figma product that appears in the People CSV activity columns.
///
/// New products appear in Figma's export over time. Seatwise lists every product
/// it knows about so that activity is never silently ignored; products whose seat
/// requirements are not published are routed to manual review (see
/// [`crate::seat_requirements`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Product {
    /// Figma Design (`last_seen_figma`, `last_edit_figma`).
    Design,
    /// Dev Mode (`last_seen_dev_mode` only).
    DevMode,
    /// FigJam.
    FigJam,
    /// Figma Slides.
    Slides,
    /// Figma Make.
    Make,
    /// Figma Sites.
    Sites,
    /// Figma Buzz.
    Buzz,
    /// Figma Weave.
    Weave,
}

/// The kind of activity recorded for a product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Activity {
    /// The person opened or viewed the product (`last_seen_*`).
    Seen,
    /// The person edited a file in the product (`last_edit_*`).
    Edit,
}

impl Product {
    /// Every known product.
    pub const ALL: [Product; 8] = [
        Product::Design,
        Product::DevMode,
        Product::FigJam,
        Product::Slides,
        Product::Make,
        Product::Sites,
        Product::Buzz,
        Product::Weave,
    ];

    /// Human-readable product name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Product::Design => "Figma Design",
            Product::DevMode => "Dev Mode",
            Product::FigJam => "FigJam",
            Product::Slides => "Figma Slides",
            Product::Make => "Figma Make",
            Product::Sites => "Figma Sites",
            Product::Buzz => "Figma Buzz",
            Product::Weave => "Figma Weave",
        }
    }

    /// Key used for this product in `seatwise.toml` (for example `[inactivity_days]`).
    #[must_use]
    pub const fn config_key(self) -> &'static str {
        match self {
            Product::Design => "design",
            Product::DevMode => "dev_mode",
            Product::FigJam => "figjam",
            Product::Slides => "slides",
            Product::Make => "make",
            Product::Sites => "sites",
            Product::Buzz => "buzz",
            Product::Weave => "weave",
        }
    }

    /// The People CSV column holding the most recent viewing activity.
    #[must_use]
    pub const fn last_seen_column(self) -> &'static str {
        match self {
            Product::Design => "last_seen_figma",
            Product::DevMode => "last_seen_dev_mode",
            Product::FigJam => "last_seen_figjam",
            Product::Slides => "last_seen_slides",
            Product::Make => "last_seen_make",
            Product::Sites => "last_seen_sites",
            Product::Buzz => "last_seen_buzz",
            Product::Weave => "last_seen_weave",
        }
    }

    /// The People CSV column holding the most recent edit, if Figma exports one.
    ///
    /// Dev Mode has no edit column.
    #[must_use]
    pub const fn last_edit_column(self) -> Option<&'static str> {
        match self {
            Product::Design => Some("last_edit_figma"),
            Product::DevMode => None,
            Product::FigJam => Some("last_edit_figjam"),
            Product::Slides => Some("last_edit_slides"),
            Product::Make => Some("last_edit_make"),
            Product::Sites => Some("last_edit_sites"),
            Product::Buzz => Some("last_edit_buzz"),
            Product::Weave => Some("last_edit_weave"),
        }
    }
}

impl fmt::Display for Product {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
