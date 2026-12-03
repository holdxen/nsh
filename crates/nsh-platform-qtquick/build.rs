//! Compiles the Qt Quick bridge when the backend is enabled.

fn main() {
    #[cfg(feature = "qt")]
    {
        use cxx_qt_build::CxxQtBuilder;

        for header in ["cpp/utils.h", "cpp/shared.h", "cpp/nsh_text_item.h"] {
            println!("cargo::rerun-if-changed={header}");
        }
        CxxQtBuilder::new()
            .qt_module("Gui")
            .qt_module("Quick")
            .cpp_files(["cpp/utils.cpp", "cpp/nsh_text_item.cpp"])
            .build();
    }
}
