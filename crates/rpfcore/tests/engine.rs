use rpfcore::meta::Format;
use rpfcore::vicerpf::hash::{joaat, name64};
use rpfcore::Engine;

fn error(r: anyhow::Result<impl Sized>) -> String {
    r.err().unwrap().to_string()
}

#[test]
fn names_are_found_by_both_hashes_until_they_are_reset() {
    let mut engine = Engine::default();
    engine.load_names("# a comment\nlevels/some_file\tfound by hand\n\n", false);
    engine.load_name_source("first_word\nsecond_word\n", Format::Words).unwrap();
    engine.finish_names();
    assert_eq!(engine.names().get(name64("levels/some_file")), Some("levels/some_file"));
    assert_eq!(engine.name32(joaat("first_word")).unwrap(), "first_word");
    assert_eq!(engine.name64(name64("second_word")).as_deref(), Some("second_word"));
    engine.reset_names();
    assert!(engine.name32(joaat("first_word")).is_none() && engine.name64(name64("second_word")).is_none());
}

#[test]
fn what_is_not_open_is_an_error() {
    let engine = Engine::default();
    assert!(error(engine.read(0, 0)).contains("archive is closed"));
    assert!(error(engine.model(3, 0)).contains("archive is closed"));
    assert!(error(engine.store_pixels(0, 0, 0, 0)).contains("store is closed"));
    assert!(engine.keys().is_none() && engine.key_file().is_err());
}

#[test]
fn many_threads_can_read_at_the_same_time() {
    fn shared<T: Send + Sync>() {}
    shared::<Engine>();
}
