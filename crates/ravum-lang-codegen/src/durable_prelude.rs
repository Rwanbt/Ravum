// Publication wrappers of `durable_fs.rs`: recorded and replayed like
// `fs::write_string` (DET-12). Part of the generated prelude only.

pub fn rv_fs_write_atomic(path: &str, contents: &str) -> Result<(), Error> {
    rv_rec::call(
        "fs::write_atomic",
        &[path, contents],
        || rv_durable_write_atomic(path, contents).map_err(|message| Error::new(&message)),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

pub fn rv_fs_append_string(path: &str, contents: &str) -> Result<(), Error> {
    rv_rec::call(
        "fs::append_string",
        &[path, contents],
        || rv_durable_append_string(path, contents).map_err(|message| Error::new(&message)),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

pub fn rv_fs_rename(from: &str, to: &str) -> Result<(), Error> {
    rv_rec::call(
        "fs::rename",
        &[from, to],
        || rv_durable_rename(from, to).map_err(|message| Error::new(&message)),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

pub fn rv_fs_remove_file(path: &str) -> Result<(), Error> {
    rv_rec::call(
        "fs::remove_file",
        &[path],
        || rv_durable_remove_file(path).map_err(|message| Error::new(&message)),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}

pub fn rv_fs_create_dir(path: &str) -> Result<(), Error> {
    rv_rec::call(
        "fs::create_dir",
        &[path],
        || rv_durable_create_dir(path).map_err(|message| Error::new(&message)),
        rv_rec::enc_unit,
        rv_rec::dec_unit,
    )
}
