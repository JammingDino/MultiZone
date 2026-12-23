//! SQLite's memory statistics off, in the test program only.
//!
//! With them on, every allocation SQLite makes takes one process-wide mutex. Hundreds of tests
//! migrating a database at once queued on it, and the kernel time cost more than the work.
//! SQLite takes this setting only before its first use, so it is set before `main`.

extern "C" fn no_memstatus() {
    use libsqlite3_sys::{sqlite3_config, SQLITE_CONFIG_MEMSTATUS};
    // SAFETY: runs before `main`, so before any thread or any other SQLite call.
    unsafe { sqlite3_config(SQLITE_CONFIG_MEMSTATUS, 0i32) };
}

#[used]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
#[cfg_attr(not(any(target_vendor = "apple", windows)), link_section = ".init_array")]
static BEFORE_MAIN: extern "C" fn() = no_memstatus;

#[test]
fn sqlite_keeps_no_memory_statistics_under_test() {
    // SAFETY: opening a database initialises SQLite; the counter is only read.
    unsafe {
        let mut db = std::ptr::null_mut();
        assert_eq!(libsqlite3_sys::sqlite3_open(c":memory:".as_ptr(), &mut db), 0);
        assert_eq!(libsqlite3_sys::sqlite3_memory_used(), 0, "statistics are still counted");
        libsqlite3_sys::sqlite3_close(db);
    }
}
