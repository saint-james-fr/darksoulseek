//! Library filesystem layout and safe names (P10). Filing jobs use these pure helpers; I/O lives behind fakes in tests.

pub mod artwork;
pub mod audit;
pub mod cover;
mod disk_guard;
mod ffmpeg;
mod filing;
mod fs;
pub(crate) mod guard;
pub mod identity;
mod intact;
mod local_file;
mod locks;
pub(crate) mod marker;
mod orphan_adopt;
mod path;
pub mod path_log;
mod present;
mod probe;
pub mod report;
mod rewrite;
pub mod scan;
mod space;
mod tags;
mod tags_writer;
mod target;
pub mod tools;
pub mod track_title;
pub mod tracklist_check;
mod unlink;
mod workers;

pub use disk_guard::{
    DiskSpaceReport, DiskSpaceShort, format_gb, read_disk_space, require_free_space,
};
pub use ffmpeg::set_bundled_ffmpeg;
pub use filing::file_into_library_for_transfer;
pub use fs::{
    LibraryError, LibraryFs, SharedLibraryFs, StdLibraryFs, base_name, staging_path,
    write_text_file,
};
pub use intact::is_damaged;
pub use local_file::{LocalFileError, Renamed};
pub use locks::FileLocks;
pub use marker::LIBRARY_MARKER;
pub use orphan_adopt::{OrphanAdoptError, OrphanAdoptOutcome};
pub use path::{
    clean_file_name, library_track_file_name, pick_album_folder, safe_path_segment,
    unique_file_name,
};
pub use present::missing_but_present;
pub use probe::{AudioTruth, read_audio};
pub use space::{
    GB_BYTES, SharedVolumeSpace, StdVolumeSpace, UnknownVolumeSpace, VolumeBytes, VolumeSpace,
    default_volume_space,
};
pub use tags::{
    NoopTagWriter, SharedTagWriter, TagPatch, TagWriter, genre_label, is_tag_empty, patch_for_track,
};
pub use tags_writer::FileTagWriter;
