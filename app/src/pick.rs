//! Native file dialogs (rfd), started by the GPUI shell when the view sets
//! `App::pick`.

use std::future::Future;
use std::path::PathBuf;

use crate::state::{PickKind, PickRequest};

pub fn run(req: PickRequest) -> impl Future<Output = Option<PathBuf>> {
    let mut d = rfd::AsyncFileDialog::new().set_title(&req.title);
    if let Some(dir) = &req.dir {
        d = d.set_directory(dir);
    }
    if let Some(n) = &req.name {
        d = d.set_file_name(n);
    }
    for (label, exts) in &req.filters {
        d = d.add_filter(label, exts);
    }
    async move {
        let handle = match req.kind {
            PickKind::Open => d.pick_file().await,
            PickKind::Save => d.save_file().await,
            PickKind::Folder => d.pick_folder().await,
        };
        handle.map(|h| h.path().to_path_buf())
    }
}
