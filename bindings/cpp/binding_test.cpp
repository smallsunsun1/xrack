#include "bindings/cpp/host_probe.hpp"

#include <cstdlib>
#include <iostream>

template<class T> concept CountWritable = requires(T& ui) { ui.set_count(1); };
static_assert(!CountWritable<probe::HostProbe>);

void require(bool condition) {
    if (!condition) throw std::runtime_error("C++ binding test assertion failed");
}

int main(int argc, char **argv) {
    try {
        require(argc == 2);
        probe::HostProbe ui(argv[1]);
        probe::SearchRow row{"XRack", {"Shenzhen", {"desktop", "UI"}}, 0.75};
        ui.set_rows({row});
        require(ui.get_count() == 1);
        auto rows = ui.get_rows();
        require(rows[0].place.tags == row.place.tags);
        require(rows[0].label == row.label);
        require(ui.invoke_echo(row).place.name == "Shenzhen");

        ui.set_state(probe::StateVariants::Ready{row.place});
        auto ready = std::get<probe::StateVariants::Ready>(ui.get_state());
        require(ready.value0.tags.size() == 2);
        ui.set_state(probe::StateVariants::Failed{"network", true});
        require(std::get<probe::StateVariants::Failed>(ui.get_state()).retryable);
        ui.set_state(probe::StateVariants::Idle{});
        require(std::holds_alternative<probe::StateVariants::Idle>(ui.get_state()));

        std::string query;
        ui.on_search([&](std::string text) { query = std::move(text); });
        ui.invoke_search("from C++");
        require(query == "from C++");

        bool rejected = false;
        try { xrack::Component invalid(argv[1], "HostProbe", "{}"); }
        catch (const std::runtime_error& error) {
            rejected = std::string_view(error.what()).find("public interface differs") != std::string_view::npos;
        }
        require(rejected);
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return EXIT_FAILURE;
    }
}
