/// Query an inherited disposition without replacing it. In particular a
/// command launched by nohup must keep ignoring SIGHUP.
pub fn signal_is_ignored(signal: i32) -> bool {
    let mut previous = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: a null new action only queries the disposition. The output
    // has the target's layout and is writable. Read only the handler field
    // on success, without invoking it. The OS rejects invalid signals.
    unsafe {
        libc::sigaction(signal, std::ptr::null(), previous.as_mut_ptr()) == 0
            && (*previous.as_ptr()).sa_sigaction == libc::SIG_IGN
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_numbers_are_not_ignored_signals() {
        assert!(!super::signal_is_ignored(-1));
    }
}
