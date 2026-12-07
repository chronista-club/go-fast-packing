//! 案件ファイル境界は全reader/writerで共有する。
pub(crate) use gfp_case_store::boundary::{
    atomic_write, create_dirs, create_new, open_append, open_read, read_string, relative,
    remove_file,
};
