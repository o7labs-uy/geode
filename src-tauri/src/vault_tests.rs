//! Los casos de git/sync/vault/moveToVault de Geode, sobre repos reales en disco.

use crate::vault::{Vault, create_local, move_to_vault};
use crate::{fsx, git};
use std::fs;
use std::path::{Path, PathBuf};

struct Dirs(tempfile::TempDir);
impl Dirs {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn vault(&self, name: &str) -> PathBuf {
        let dir = fsx::normalize(&self.0.path().join(name));
        fs::create_dir_all(&dir).unwrap();
        git::ensure_repo(&dir).unwrap();
        dir
    }
    /// Repo "en la nube".
    fn cloud(&self) -> String {
        let dir = self.0.path().join("nube.git");
        git2::Repository::init_opts(&dir, git2::RepositoryInitOptions::new().bare(true).initial_head("main")).unwrap();
        dir.to_string_lossy().replace('\\', "/")
    }
}
fn put(dir: &Path, path: &str, content: impl AsRef<[u8]>) {
    let p = dir.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}
fn read(dir: &Path, path: &str) -> String {
    fs::read_to_string(dir.join(path)).unwrap()
}
fn commit(dir: &Path, m: &str) -> String {
    git::commit(dir, m).unwrap().unwrap()
}
fn history(dir: &Path, path: &str) -> Vec<String> {
    let versions = git::note_history(dir, path).unwrap();
    versions.iter().map(|v| git::read_at(dir, v["oid"].as_str().unwrap(), path).unwrap().unwrap()).collect()
}
fn clean(dir: &Path) -> bool {
    git::changes(dir).unwrap().is_empty()
}

#[test]
fn detects_same_size_same_second_edits() {
    let d = Dirs::new();
    let v = d.vault("v");
    assert_eq!(git::commit(&v, "vacío").unwrap(), None);
    for i in 0..5 {
        put(&v, "a.md", format!("versión {i}\r\n"));
        commit(&v, "x");
        assert!(clean(&v));
    }
    // Los finales de línea viajan crudos, diga lo que diga .gitattributes.
    put(&v, ".gitattributes", "* text=auto eol=lf\n");
    commit(&v, "attrs");
    assert_eq!(history(&v, "a.md").last().unwrap(), "versión 4\r\n");
    assert_eq!(git::pending_line_stat(&v).unwrap()["added"], 0);
}

#[test]
fn pending_files_show_what_the_counter_counts() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "borrada.md", "x\ny\n");
    put(&v, "cambia.md", "a\n-- b\nc\n");
    put(&v, "vacía.md", "");
    commit(&v, "base");
    fs::remove_file(v.join("borrada.md")).unwrap();
    put(&v, "cambia.md", "a\nc\nd\n");
    put(&v, "nueva.md", "n\n");
    put(&v, "vacía.md", "ya no\n");
    put(&v, "foto.png", "\0\0");
    let files = git::pending_files(&v).unwrap();
    let shown: Vec<_> = files.iter().map(|f| (f["path"].as_str().unwrap(), f["status"].as_str().unwrap())).collect();
    assert_eq!(shown, [("borrada.md", "deleted"), ("cambia.md", "modified"), ("nueva.md", "added"), ("vacía.md", "modified")]);
    let count = |sign: char| -> usize {
        let body = |f: &serde_json::Value| f["patch"].as_str().unwrap().split_once("\n@@").unwrap().1.to_string();
        files.iter().map(|f| body(f).lines().filter(|l| l.starts_with(sign)).count()).sum()
    };
    let stat = git::pending_line_stat(&v).unwrap();
    assert_eq!((count('+'), count('-')), (3, 3));
    assert_eq!((stat["added"].as_u64(), stat["removed"].as_u64()), (Some(3), Some(3)));
}

#[test]
fn commit_under_and_paths_leave_the_rest_pending() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "Bandeja/x.md", "x");
    put(&v, "b.md", "b");
    git::commit_under(&v, "bandeja", "antes de eliminar").unwrap().unwrap();
    assert_eq!(git::changes(&v).unwrap(), ["b.md"]);
    let ia = git::Author { name: "IA".into(), email: "ia@geode".into() };
    git::commit_paths(&v, &["b.md".into()], "ia", Some(ia)).unwrap().unwrap();
    assert_eq!(git::note_history(&v, "b.md").unwrap()[0]["author"], "IA");
    assert!(git::commit_paths(&v, &["../x".into()], "no", None).is_err());
    assert!(git::commit_paths(&v, &[".git/config".into()], "no", None).is_err());
}

#[test]
fn restore_keeps_head_and_the_newer_version() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "a.md", "uno");
    put(&v, "img.png", [0u8, 1, 255]);
    let v1 = commit(&v, "v1");
    put(&v, "a.md", "dos");
    put(&v, "sub/nueva.md", "n");
    let v2 = commit(&v, "v2");
    git::restore_tree(&v, &v1).unwrap();
    assert_eq!((read(&v, "a.md").as_str(), v.join("sub/nueva.md").exists()), ("uno", false));
    assert_eq!(git::graph(&v, vec![]).unwrap()["head"]["oid"], v2);
    assert_eq!(git::read_at(&v, &v1, "sub/nueva.md").unwrap(), None);
    let names: Vec<_> = git::tree_at(&v, &v1).unwrap().into_iter().map(|n| n.name).collect();
    assert_eq!(names, ["a.md", "img.png"]);
    assert_eq!(git::changed_files(&v, &v2).unwrap(), ["a", "nueva"]);
    assert!(git::commit_diff(&v, &v1).unwrap().iter().any(|f| f["patch"].as_str().unwrap().contains("\n-dos")));
}

#[test]
fn editing_an_old_version_forks_and_merges_back() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "a.md", "1");
    let v1 = commit(&v, "v1");
    put(&v, "a.md", "2");
    let v2 = commit(&v, "v2");
    git::checkout(&v, &v1).unwrap();
    assert_eq!((read(&v, "a.md").as_str(), git::current_branch(&v)), ("1", None));
    put(&v, "b.md", "b");
    commit(&v, "bifurca");
    assert_eq!(git::current_branch(&v).as_deref(), Some("trabajo-1"));
    let g = git::graph(&v, vec![]).unwrap();
    let lane = |oid: &str| g["commits"].as_array().unwrap().iter().find(|c| c["oid"] == oid).unwrap()["lane"].clone();
    assert_eq!((lane(&v2), lane(g["head"]["oid"].as_str().unwrap())), (0.into(), 1.into()));
    git::merge_branch(&v).unwrap();
    assert_eq!((git::current_branch(&v).as_deref(), read(&v, "b.md").as_str()), (Some("main"), "b"));
    assert!(clean(&v));
    assert!(git::delete_branch(&v, "main").is_err());
    let b = git::create_branch(&v, &v2, "mi idea?").unwrap();
    assert_eq!(b, "mi-idea");
    git::delete_branch(&v, &b).unwrap();
    assert_eq!(git::add_tag(&v, &v2, "borrador  final").unwrap(), "borrador-final");
    assert!(git::add_tag(&v, &v2, "borrador final").is_err());
}

#[test]
fn case_only_rename_survives_restore() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "nota.md", "x");
    let v1 = commit(&v, "v1");
    Vault::open(&v).unwrap().rename("nota.md", "Nota.md").unwrap();
    commit(&v, "v2");
    git::restore_tree(&v, &v1).unwrap();
    assert_eq!(read(&v, "nota.md"), "x");
}

#[test]
fn gitignore_is_respected() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, ".gitignore", "secreto.md\n");
    put(&v, "secreto.md", "clave");
    commit(&v, "v1");
    assert!(clean(&v));
    assert_eq!(git::read_at(&v, git::graph(&v, vec![]).unwrap()["head"]["oid"].as_str().unwrap(), "secreto.md").unwrap(), None);
}

/// Dos computadoras contra la misma nube: nada de ninguna se pierde.
#[test]
fn sync_between_computers_never_loses_anything() {
    let d = Dirs::new();
    let (a, url) = (d.vault("A"), d.cloud());
    put(&a, "Nota.md", "uno\ndos\ntres\n");
    put(&a, "Otra.md", "otra\n");
    put(&a, "foto.png", [0x89, 0x50, 0, 1]);
    commit(&a, "inicio");
    git::set_remote(&a, &url).unwrap();
    assert_eq!(git::get_remote(&a).as_deref(), Some(url.as_str()));
    let first = git::sync(&a, &url, "").unwrap();
    assert_eq!((first.pulled, git::ahead_count(&a, Some(&first.oid))), (false, 0));

    let b = fsx::normalize(&d.0.path().join("B"));
    fs::create_dir(&b).unwrap();
    git::clone(&b, &url, "").unwrap();
    assert!(clean(&b));
    assert_eq!(read(&b, "Nota.md"), "uno\ndos\ntres\n");

    // Solo cambió la otra: avanza sin commit extra.
    put(&b, "Nota.md", "uno\ndos (B)\ntres\n");
    commit(&b, "B1");
    let sb = git::sync(&b, &url, "").unwrap();
    let sa = git::sync(&a, &url, "").unwrap();
    assert_eq!((sa.pulled, &sa.oid), (true, &sb.oid));

    // Partes distintas de la misma nota, y algo sin versionar.
    put(&b, "Nota.md", "uno\ndos (B)\ntres (B)\n");
    put(&b, "borrada-en-a.md", "b");
    git::commit(&b, "B2").unwrap();
    git::sync(&b, &url, "").unwrap();
    put(&a, "Nota.md", "uno (A)\ndos (B)\ntres\n");
    put(&a, "Nueva.md", "sin versionar");
    let sa = git::sync(&a, &url, "").unwrap();
    assert!(sa.cloud_copies.is_empty());
    assert_eq!(read(&a, "Nota.md"), "uno (A)\ndos (B)\ntres (B)\n");
    assert_eq!(read(&a, "Nueva.md"), "sin versionar");

    // Conflicto en el mismo renglón y en una imagen; una nota borrada acá y editada allá.
    git::sync(&b, &url, "").unwrap();
    put(&b, "Nota.md", "uno (A)\nNUBE\ntres (B)\n");
    put(&b, "foto.png", [0x89, 0, 0xbb]);
    put(&b, "Otra.md", "editada en B");
    commit(&b, "B3");
    git::sync(&b, &url, "").unwrap();
    put(&a, "Nota.md", "uno (A)\nLOCAL\ntres (B)\n");
    put(&a, "foto.png", [0x89, 0, 0xaa]);
    fs::remove_file(a.join("Otra.md")).unwrap();
    let sa = git::sync(&a, &url, "").unwrap();
    assert_eq!(sa.cloud_copies, ["Nota (versión de la nube).md", "foto (versión de la nube).png"]);
    assert_eq!(read(&a, "Nota.md"), "uno (A)\nLOCAL\ntres (B)\n");
    assert_eq!(read(&a, "Nota (versión de la nube).md"), "uno (A)\nNUBE\ntres (B)\n");
    let origin = git::cloud_origin(&a, "Nota.md", &sa.cloud_copies[0]).unwrap();
    assert_eq!(origin["base"], "uno (A)\ndos (B)\ntres (B)\n");
    assert!(origin["mine"].is_i64() && origin["theirs"].is_i64());
    assert!(git::cloud_origin(&a, "Nota.md", "Nueva.md").unwrap()["base"].is_null());
    assert_eq!(fs::read(a.join("foto.png")).unwrap(), [0x89, 0, 0xaa]);
    assert_eq!(fs::read(a.join("foto (versión de la nube).png")).unwrap(), [0x89, 0, 0xbb]);
    assert_eq!(read(&a, "Otra.md"), "editada en B");
    assert!(clean(&a));
    git::sync(&b, &url, "").unwrap();
    assert_eq!(read(&b, "Nota.md"), "uno (A)\nLOCAL\ntres (B)\n");
}

#[test]
fn first_backup_of_an_empty_vault_adopts_the_cloud() {
    let d = Dirs::new();
    let (a, b, url) = (d.vault("A"), d.vault("B"), d.cloud());
    put(&a, "n.md", "a");
    commit(&a, "a");
    git::sync(&a, &url, "").unwrap();
    assert!(git::sync(&b, &url, "").unwrap().pulled);
    assert_eq!(read(&b, "n.md"), "a");
}

fn two_vaults(d: &Dirs) -> (PathBuf, PathBuf) {
    let (a, b) = (d.vault("A"), d.vault("B"));
    put(&b, "Propia.md", "de B");
    commit(&b, "B1");
    put(&a, "Proy/Nota.md", "v1");
    put(&a, "Otra.md", "otra");
    commit(&a, "primera");
    put(&a, "Proy/Nota.md", "v2");
    commit(&a, "segunda");
    (a, b)
}

#[test]
fn moves_a_note_with_its_history() {
    let d = Dirs::new();
    let (a, b) = two_vaults(&d);
    put(&a, "Proy/Nota.md", "v3");
    move_to_vault(&a, &b, "Proy/Nota.md").unwrap();
    assert!(!a.join("Proy/Nota.md").exists());
    assert_eq!(history(&b, "Proy/Nota.md"), ["v1", "v2", "v3"]);
    assert_eq!(history(&a, "Proy/Nota.md"), ["v1", "v2", "v3"]);
    assert!(clean(&a) && clean(&b));
    // Volver a una versión traída no borra el resto del cuaderno.
    let versions = git::note_history(&b, "Proy/Nota.md").unwrap();
    assert_eq!(versions[0]["message"], "primera");
    git::restore_tree(&b, versions[0]["oid"].as_str().unwrap()).unwrap();
    assert_eq!((read(&b, "Proy/Nota.md").as_str(), read(&b, "Propia.md").as_str()), ("v1", "de B"));
    let g = git::graph(&b, vec![]).unwrap();
    assert!(g["commits"].as_array().unwrap().iter().all(|c| c["lane"] == 0));
}

#[test]
fn round_trip_does_not_duplicate_versions() {
    let d = Dirs::new();
    let (a, b) = two_vaults(&d);
    move_to_vault(&a, &b, "Proy").unwrap();
    move_to_vault(&b, &a, "Proy").unwrap();
    assert_eq!(history(&a, "Proy/Nota.md"), ["v1", "v2", "v2"]);
    assert!(!b.join("Proy").exists());
}

#[test]
fn move_never_overwrites_nor_escapes() {
    let d = Dirs::new();
    let (a, b) = two_vaults(&d);
    put(&b, "Proy/Nota.md", "ajena");
    let fails = |to: &Path, p: &str, why: &str| {
        let e = move_to_vault(&a, to, p).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    };
    fails(&b, "Proy/Nota.md", "Ya existe");
    fails(&b, ".git", "No se puede mover");
    fails(&b, "../B", "fuera del cuaderno");
    fails(&a, "Proy", "Ya está");
    fs::create_dir(a.join("Proy/Sub")).unwrap();
    fails(&a.join("Proy/Sub"), "Proy", "dentro de esa carpeta");
    assert_eq!((read(&a, "Proy/Nota.md").as_str(), read(&b, "Proy/Nota.md").as_str()), ("v2", "ajena"));
}

#[test]
fn move_takes_the_attachments_it_uses() {
    let d = Dirs::new();
    let (a, b) = two_vaults(&d);
    put(&a, "adjuntos/sola.png", [1u8, 0, 255]);
    put(&a, "adjuntos/dos (1).png", [2u8]);
    put(&a, "Proy/Nota.md", "![[sola.png]] ![x](../adjuntos/dos%20(1).png)");
    put(&a, "Otra.md", "![[dos (1).png]]");
    move_to_vault(&a, &b, "Proy/Nota.md").unwrap();
    assert!(b.join("adjuntos/sola.png").exists() && b.join("adjuntos/dos (1).png").exists());
    assert!(!a.join("adjuntos/sola.png").exists() && a.join("adjuntos/dos (1).png").exists());
}

#[test]
fn vault_files() {
    let d = Dirs::new();
    let v = Vault::open(&d.vault("v")).unwrap();
    assert!(v.write_note("../fuera.md", "x").is_err());
    put(&v.root, "Zeta.md", "ver [[Canción]] y #trabajo/x");
    put(&v.root, "sub/Canción.md", "---\nestado: hecho\n---\nLa letra");
    put(&v.root, "sub/doc.pdf", "p");
    put(&v.root, "raro.exe", "x");
    let files = v.list_files().unwrap();
    assert_eq!(files, ["sub/Canción.md", "sub/doc.pdf", "Zeta.md"]);
    assert_eq!(v.search("cancion").unwrap()[0].path, "sub/Canción.md");
    assert_eq!(v.search("#trabajo").unwrap()[0].matches[0].text, "#trabajo/x");
    assert_eq!(v.search("estado:hecho letra").unwrap().len(), 1);
    assert_eq!(v.search("estado:hecho").unwrap()[0].matches[0].text, "estado:");
    assert_eq!(v.backlinks("sub/Canción.md").unwrap()[0].path, "Zeta.md");
    let rows = v.table("sub", "estado:hecho").unwrap();
    assert_eq!((rows.len(), &rows[0]["props"]["estado"]), (1, &serde_json::json!("hecho")));
    assert!(v.table("", "estado:otro").unwrap().is_empty());
    assert_eq!(v.table("", "zeta").unwrap().len(), 1);
    assert_eq!(v.graph().unwrap(), serde_json::json!({"nodes": ["sub/Canción.md", "Zeta.md"], "links": [[0, 1]]}));
    assert!(v.set_views(&serde_json::json!({"a": 1})).is_err());
    v.set_views(&serde_json::json!([{"name": "A"}])).unwrap();
    assert_eq!(v.views()[0]["name"], "A");
    v.rename("sub/Canción.md", "sub/Tema.md").unwrap();
    let plan = v.plan_link_updates("sub/Canción.md", "sub/Tema.md").unwrap();
    v.apply_link_updates(&plan).unwrap();
    assert_eq!(v.read_note("Zeta.md").unwrap(), "ver [[Tema]] y #trabajo/x");
    assert!(v.create_note_at("Zeta", "").is_err());
    assert_eq!(v.create_note("").unwrap().path, "Nueva nota.md");
    assert_eq!(v.create_note("").unwrap().path, "Nueva nota 1.md");
    assert_eq!(v.duplicate("Zeta.md").unwrap().path, "Zeta copia.md");
    assert_eq!(v.duplicate("sub").unwrap().path, "sub copia");
    assert_eq!(v.save_attachment("a#b.png", b"x", None).unwrap(), "adjuntos/ab.png");
    assert_eq!(v.save_attachment("ab.png", b"x", None).unwrap(), "adjuntos/ab 2.png");
    assert!(v.save_attachment("image.png", b"x", None).unwrap().starts_with("adjuntos/Pegado 20"));
    put(&v.root, ".obsidian/app.json", r#"{"attachmentFolderPath":"./img"}"#);
    assert_eq!(v.save_attachment("c.png", b"x", Some("sub/Tema.md")).unwrap(), "sub/img/c.png");
    assert!(v.set_bookmarks(vec!["../x".into()]).is_err());
    let base = d.0.path().join("Docs/Geode");
    assert!(create_local("Mi: cuaderno", &base).unwrap().ends_with("Mi cuaderno"));
    assert!(create_local("Mi: cuaderno", &base).unwrap().ends_with("Mi cuaderno (2)"));
}

#[test]
fn note_versions_bring_the_text_of_the_current_line_only() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "a.md", "uno");
    let first = commit(&v, "a");
    git::create_branch(&v, &first, "prueba").unwrap();
    put(&v, "a.md", "en la rama");
    commit(&v, "b");
    let texts = || git::note_versions(&v, "a.md").unwrap().iter().map(|x| x["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(texts(), ["uno", "en la rama"]);
    git::checkout(&v, &first).unwrap();
    assert_eq!(texts(), ["uno"]);
}

#[test]
fn lists_pending_tasks_like_the_interface() {
    let d = Dirs::new();
    let v = d.vault("v");
    put(&v, "a.md", "---\nx: '- [ ] no'\n---\n- [ ] sí ñandú\r\n- [x] hecha\n> 1. [ ] citada\n```\n- [ ] código\n```\n%% é\n- [ ] comentario\n%%\n- [ ]\n* [ ] última");
    put(&v, "Plantillas/p.md", "- [ ] molde");
    let tasks = Vault { root: v.clone() }.tasks().unwrap();
    let got: Vec<_> = tasks.iter().map(|x| (x["line"].as_u64().unwrap(), x["text"].as_str().unwrap())).collect();
    assert_eq!(got, [(3, "sí ñandú"), (5, "citada"), (13, "última")]);
}
