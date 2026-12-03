use std::ffi::c_void;


pub use ffi::create_text_node;


mod ffi {
    use std::ffi::c_void;

    pub(super) type Function = extern "C" fn(*mut c_void);
    pub(super) type Cleaner = extern "C" fn(Function, *mut c_void);
    unsafe extern "C" {
        pub(super) fn post_to_main_thread(call: Function, arg: *mut c_void, cleaner: Cleaner);
        pub fn create_text_node(id: u32);
    }
}


pub fn post_to_main_thread(f: impl FnOnce() + Send + 'static) {

    struct Baton {
        f: Option<Box<dyn FnOnce() + Send + 'static>>
    }

    let baton = Box::new(Baton { f: Some(Box::new(f)) });

    let baton = Box::into_raw(baton);

    extern "C" fn call(arg: *mut c_void) {
        let baton = arg as *mut Baton;

        unsafe {
            (baton.as_mut().unwrap().f.take().unwrap())();
        }
    }

    extern "C" fn cleaner(_: ffi::Function, arg: *mut c_void) {
        let baton = arg as *mut Baton;

        unsafe {
            let _ = Box::from_raw(baton);
        }
    }

    unsafe {
        ffi::post_to_main_thread(call,baton as _, cleaner);
    }
}