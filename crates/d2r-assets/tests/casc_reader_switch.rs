//! Installed CPU regression. A separate integration binary owns the process-wide GameFiles state.
use d2r_assets::{casc::CascSource, gamefiles, gamefiles_index};
use std::path::PathBuf;

#[test]
#[ignore = "requires installed D2R, direct GameFiles mode and an isolated cache"]
fn installed_shared_stream_and_direct_reads_agree() {
    let game = PathBuf::from(std::env::var_os("D2R_GAME").expect("explicit installation required"));
    let cache = PathBuf::from(std::env::var_os("D2R_GAME_FILES").expect("private cache required"));
    assert!(game.is_absolute() && cache.is_absolute());
    assert!(!gamefiles::offline() && !gamefiles::mirror_enabled());
    assert!(gamefiles::active().is_none());
    let build = CascSource::build_key(&game).unwrap();
    let index_key = gamefiles_index::build_key(&game).unwrap();
    let paths = ["data/global/dataversionbuild.txt", "data/global/excel/objects.txt"];
    let mut source = CascSource::open(&game).unwrap();
    assert!(!source.version().is_empty());
    let list = source.list().unwrap();
    let expected = paths.map(|name| {
        let mut rows = list.iter().filter(|row| row.path == name);
        let row = rows.next().expect("required catalogue row");
        assert!(rows.next().is_none() && row.available && row.size > 0);
        (row.size, row.ckey)
    });
    drop(list);
    source.prepare_keys().unwrap();
    let reads = std::thread::scope(|scope| {
        let workers = paths.map(|name| {
            let mut reader = source.share();
            scope.spawn(move || reader.read_raw_ckey(name).unwrap())
        });
        workers.map(|worker| worker.join().unwrap())
    });
    for ((name, (size, key)), (bytes, actual_key)) in paths.into_iter().zip(expected).zip(&reads) {
        assert_eq!(bytes.len() as u64, size);
        assert_eq!(*actual_key, Some(key));
        let mut streamed = Vec::new();
        assert_eq!(source.extract_to(name, &mut streamed).unwrap(), [key]);
        assert_eq!(&streamed, bytes);
        let mut limited = source.share();
        limited.max_bytes = u32::try_from(size - 1).unwrap();
        for err in [
            limited.read_raw(name).unwrap_err(),
            limited.extract_to(name, &mut std::io::sink()).unwrap_err(),
        ] {
            assert!(!err.0.contains("not in the game storage"), "{err}");
        }
        assert_eq!(source.read_raw(name).unwrap(), *bytes);
    }
    let missing = "data/__casc_reader_switch_missing__.bin";
    assert!(source.read_raw(missing).unwrap_err().0.contains("not in the game storage"));
    drop(source);

    let files = gamefiles::require();
    assert_eq!(files.mirror(), cache.join("game"));
    let stored = gamefiles_index::load(files.mirror(), &index_key).unwrap();
    for ((name, (size, key)), (bytes, _)) in paths.into_iter().zip(expected).zip(reads) {
        assert_eq!(stored.get(name), Some(&(key, size)));
        assert_eq!(files.content_key_bytes(name), Some(key));
        assert_eq!(files.read(name).unwrap(), bytes);
        assert_eq!(files.read(&name.to_ascii_uppercase().replace('/', "\\")).unwrap(), bytes);
        assert!(!files.mirror().join(name).exists());
    }
    assert_eq!(files.read_io(missing).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    let stats = files.stats();
    assert_eq!((stats.extracted, stats.hits, stats.absent), (2, 2, 1));
    assert_eq!(CascSource::build_key(&game).unwrap(), build);
    assert_eq!(gamefiles_index::build_key(&game).unwrap(), index_key);
    eprintln!("installed CASC direct reads, shared keys, bounded streams and cache hits verified");
}
