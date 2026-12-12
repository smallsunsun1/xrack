#include "bindings/cpp/host_probe.hpp"

#include <cstdlib>
#include <iostream>

template<class T> concept CountWritable = requires(T& ui) { ui.set_count(1); };
static_assert(!CountWritable<probe::HostProbe>);

void require(bool condition) {
    if (!condition) throw std::runtime_error("C++ binding test assertion failed");
}

void check_calendar_values() {
    xrack::Value date(xrack_date({2028, 2, 29}));
    xrack_date_fields day{};
    require(xrack_value_kind(date.get()) == 9);
    require(xrack_read_date(date.get(), &day) == 0);
    require(day.year == 2028 && day.month == 2 && day.day == 29);
    require(xrack_date({2027, 2, 29}) == nullptr);

    xrack::Value time(xrack_time({14, 38, 28}));
    xrack_time_fields clock{};
    require(xrack_value_kind(time.get()) == 10);
    require(xrack_read_time(time.get(), &clock) == 0);
    require(clock.hour == 14 && clock.minute == 38 && clock.second == 28);
    require(xrack_time({24, 0, 0}) == nullptr);
    require(xrack_read_time(date.get(), &clock) == -1);
}

int main(int argc, char **argv) {
    try {
        require(argc == 2 || (argc == 3 && std::string_view(argv[2]) == "--embedded"));
        check_calendar_values();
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

        if (argc == 3) {
            auto view = ui.embed(840, 288, 2);
            view.focus(true);
            auto image = view.render();
            require(image.width() == 840 && image.height() == 288);
            require(image.rgba().size() == 840 * 288 * 4);
            view.pointer(xrack::EmbeddedView::Pointer::Move, 200, 24);
            view.pointer(xrack::EmbeddedView::Pointer::Down, 200, 24);
            view.pointer(xrack::EmbeddedView::Pointer::Up, 200, 24);
            require(query == "XRack");
            view.resize(630, 216, 1.5f);
            require(view.render().width() == 630);
            require(!view.ime_area());
            (void)view.next_frame_delay();
            require(image.rgba().size() == 840 * 288 * 4);
        }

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
