use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(
        QmlModule::new("com.nsh.cxx_qt")
    )
    .qt_module("Qml")
    .qt_module("Quick")
    .cpp_files(["cpp/utils.cpp", "cpp/nsh_text_item.h", "cpp/nsh_text_item.cpp"])
    .include_dir("cpp")
    .build();
}