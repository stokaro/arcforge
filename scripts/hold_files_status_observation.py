"""Delay the real Atlas watch reply in the disposable native screenshot build."""

from pathlib import Path
import sys


worker = Path(sys.argv[1]) / "crates/ui-egui/src/filesystem.rs"
source = worker.read_text()
before = """        if let Some(update) = watch_updates.try_iter().last() {
            let reply = watcher.configure(update);"""
after = """        if let Some(update) = watch_updates.try_iter().last() {
            // In the capture build, wait for the observer to finish sampling the
            // genuine pending status before delivering Atlas's real watch reply.
            if let Some(gate) = std::env::var_os("ARCFORGE_PROBE_WATCH_GATE")
                && update.paths.iter().any(|path| path.file_name() == Some(OsStr::new("Atlas")))
            {
                let gate = PathBuf::from(gate);
                let deadline = Instant::now() + Duration::from_secs(10);
                while !gate.is_file() && Instant::now() < deadline && !shutdown.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            let reply = watcher.configure(update);"""
assert source.count(before) == 1, "The Files worker changed; review the diagnostic overlay before using it"
worker.write_text(source.replace(before, after))
