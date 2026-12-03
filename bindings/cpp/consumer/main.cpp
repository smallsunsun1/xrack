#include "host_probe.hpp"

#include <cstdlib>
#include <iostream>

int main(int argc, char** argv) {
    try {
        if (argc < 2 || (argc == 3 && std::string_view(argv[2]) != "--window") || argc > 3) {
            std::cerr << "Usage: sdk_consumer HOST_PROBE.mlir [--window]\n";
            return EXIT_FAILURE;
        }

        probe::HostProbe ui(argv[1]);
        probe::SearchRow row{"XRack", {"Local", {"SDK", "C++20"}}, 1.0};
        ui.set_rows({row});
        auto echoed = ui.invoke_echo(row);
        if (ui.get_count() != 1 || echoed.place.tags != row.place.tags) {
            throw std::runtime_error("Installed SDK returned an unexpected record");
        }

        if (argc == 3) {
            bool completed = false;
            ui.set_rows({});
            ui.on_search_async([&](std::string query) -> xrack::Task {
                auto item = co_await xrack::background([query] {
                    return probe::SearchRow{query, {"Worker", {"SDK"}}, 1.0};
                });
                ui.set_rows({std::move(item)});
                completed = ui.get_count() == 1;
                xrack::quit_window();
            });
            ui.set_auto_search(true);
            ui.run();
            if (!completed) {
                throw std::runtime_error("The SDK window closed before completing the coroutine");
            }
        }
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return EXIT_FAILURE;
    }
}
