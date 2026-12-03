#include "bindings/cpp/host_probe.hpp"

#include <cstdint>
#include <cstdlib>
#include <iostream>

int main(int argc, char **argv) {
    const bool smoke = argc == 3 && std::string_view(argv[2]) == "--smoke";
    if (argc != 2 && !smoke) {
        std::cerr << "Usage: async_demo HOST_PROBE.mlir [--smoke]\n";
        return EXIT_FAILURE;
    }
    try {
        probe::HostProbe ui(argv[1]);
        bool completed = false;
        std::uint64_t latest = 0;
        ui.on_search_async([&](std::string query) -> xrack::Task {
            const auto request = ++latest;
            auto row = co_await xrack::background([query] {
                // This work runs on the worker. Pass plain C++ values back.
                return probe::SearchRow{query, {"Local search", {"C++20", "XRack"}}, 1.0};
            });
            if (request == latest) {
                ui.set_state(probe::StateVariants::Ready{row.place});
                ui.set_rows({std::move(row)});
                if (smoke) {
                    completed = ui.get_count() == 1;
                    xrack::quit_window();
                }
            }
        });
        ui.set_auto_search(smoke);
        ui.run();
        if (smoke && !completed) return EXIT_FAILURE;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return EXIT_FAILURE;
    }
}
