//! Compiles the Qt Quick bridge when the backend is enabled.

fn main() {
    #[cfg(feature = "qt")]
    {
        use cxx_qt_build::CxxQtBuilder;

        for source in [
            "cpp/utils.h",
            "cpp/shared.h",
            "cpp/nsh_text_item.h",
            "cpp/qml_bridge.h",
            "cpp/qml_bridge.cpp",
            "cpp/utils.cpp",
            "cpp/nsh_text_item.cpp",
            "cpp/nsh_decoration.cpp",
            "cpp/nsh_image_item.cpp",
            "cpp/nsh_transform.cpp",
            "tests/qtquick/host.cpp",
        ] {
            println!("cargo::rerun-if-changed={source}");
        }
        let builder = CxxQtBuilder::new()
            .qt_module("Gui")
            .qt_module("Quick")
            .qt_module("Qml")
            .qt_module("Widgets")
            .cpp_files([
                "cpp/qml_bridge.h",
                "cpp/qml_bridge.cpp",
                "cpp/utils.cpp",
                "cpp/nsh_text_item.cpp",
                "cpp/nsh_decoration.cpp",
                "cpp/nsh_image_item.cpp",
                "cpp/nsh_transform.cpp",
            ]);
        #[cfg(feature = "qt-test")]
        let builder = builder
            .qt_module("Qml")
            .qt_module("Widgets")
            .qt_module("Test")
            .cpp_file("tests/qtquick/host.cpp");
        builder.build();
    }
}
