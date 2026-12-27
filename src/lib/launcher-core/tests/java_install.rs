//! Installing a managed Java from a provider's archive.

#[path = "horizon_engine_support/mod.rs"]
mod support;

use launcher_core::java::javamanager;
use support::{archive, archive_name, pin_home, program, Server};

#[test]
fn an_archive_with_one_top_folder_installs() {
    pin_home();
    let server = Server::start();
    let java = format!("bin/{}", program("java"));
    let link = server.put(&format!("/{}", archive_name()), archive(&[(java.as_str(), b"java")]));

    javamanager::install("azul", "25.0.1", &link, None).unwrap();

    let home = javamanager::manager_root().unwrap().join("java/azul-java-25.0.1");
    assert!(home.join(&java).is_file());
    assert!(!home.join(archive_name()).exists());
}
