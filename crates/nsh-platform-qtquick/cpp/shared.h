

#pragma once

#include <cstdint>

typedef void (*Function)(void *arg);

typedef void (*Cleaner)(Function call, void *arg);

extern "C" void post_to_main_thread(Function call, void *arg, Cleaner cleaner);

struct AppOptions {
    int argc;
    char **argv;
    const char *title;
    std::int32_t width;
    std::int32_t height;
};

extern "C" int run_app(AppOptions options);

extern "C" void create_text_node(std::uint32_t node_id);

extern "C" void create_view_node(std::int32_t node_id);