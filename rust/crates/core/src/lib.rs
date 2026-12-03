//! CardMirror core: the document model, editing operations, and the
//! `.docx` / `.cmir` file formats. No UI code lives here.

pub mod autocorrect;
pub mod cloud;
pub mod cites;
pub mod cleanup;
pub mod clipboard_html;
pub mod custom_styles;
pub mod named;
pub mod plugin_extract;
pub mod colors;
pub mod collab;
pub mod condense;
pub mod decrypt;
pub mod doc_diff;
pub mod docid;
pub mod docx_export;
pub mod docx_import;
pub mod edit;
pub mod flow;
pub mod export;
pub mod history;
pub mod home;
pub mod html_paste;
pub mod learn;
pub mod model;
pub mod native;
pub mod authorsearch;
pub mod readmode;
pub mod readtime;
pub mod speechname;
pub mod search;
pub mod shrink;
pub mod similar;
pub mod sharing;
pub mod spell;
pub mod style_clean;
pub mod plugin_install;
pub mod timer;
pub mod update;
pub mod voice;
pub mod zones;

pub use docx_export::{export_docx, ExportOptions};
pub use docx_import::{import_docx, ImportReport};
pub use edit::{Pos, Selection};
pub use model::*;
pub use native::{parse_native, serialize_native};
