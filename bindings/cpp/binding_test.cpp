#include "bindings/cpp/host_probe.hpp"

#include <cstdlib>
#include <future>
#include <iostream>

template<class T> concept CountWritable = requires(T& ui) { ui.set_count(1); };
static_assert(!CountWritable<probe::HostProbe>);
template<class T> concept CanOverrideSelect = requires { &T::on_select; };
template<class T> concept CanInvokeSelected = requires { &T::invoke_selected; };
static_assert(!CanOverrideSelect<probe::HostProbe> && !CanInvokeSelected<probe::HostProbe>);

void require(bool condition) {
    if (!condition) throw std::runtime_error("C++ binding test assertion failed");
}

void check_observation_lifetime(std::string_view file) {
    using xrack::detail::bytes;
    struct Events { int wakes = 0; int releases = 0; } events;
    const auto wake = [](void* data) { ++static_cast<Events*>(data)->wakes; };
    const auto release = [](void* data) { ++static_cast<Events*>(data)->releases; };
    auto* component = xrack_open(bytes(file), bytes("HostProbe"), bytes(probe::interface_json));
    require(component != nullptr);
    require(xrack_observe(component, bytes("missing"), wake, &events, release) == nullptr);
    require(events.releases == 1);
    const auto key = bytes("auto-search");
    auto* watch = xrack_observe(component, key, wake, &events, release);
    require(watch != nullptr);
    const auto sample = [&] {
        xrack::Value value(xrack_observation_read(watch));
        uint8_t current = 0;
        require(xrack_read_bool(value.get(), &current) == 0);
        return current;
    };
    const auto set = [&](bool enabled) {
        xrack::Value value(xrack_bool(enabled));
        require(xrack_set(component, key, value.get()) == 0);
    };
    require(!sample());
    set(true);
    set(false);
    set(true);
    require(events.wakes == 1 && sample());
    set(false);
    require(events.wakes == 2);
    xrack_observation_drop(watch);
    set(true);
    require(events.releases == 2 && events.wakes == 2);
    watch = xrack_observe(component, key, wake, &events, release);
    require(watch != nullptr && sample());
    xrack_close(component);
    require(xrack_observation_read(watch) == nullptr);
    xrack_observation_drop(watch);
    require(events.releases == 3);
}

void check_color_schemes() {
    for (int32_t tag : {0, 1, 2}) {
        xrack::Value scheme(xrack_color_scheme(tag));
        int32_t value = -1;
        require(xrack_value_kind(scheme.get()) == 13);
        require(xrack_read_color_scheme(scheme.get(), &value) == 0 && value == tag);
        require(xrack_read_color_scheme(scheme.get(), nullptr) == -1);
    }
    require(xrack_color_scheme(-1) == nullptr);
    require(xrack_color_scheme(3) == nullptr);
    xrack::Value plain(xrack_int(1));
    int32_t result = 0;
    require(xrack_read_color_scheme(plain.get(), &result) == -1);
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

void check_state_write_failures(std::string_view file) {
    using xrack::detail::bytes;
    const xrack_bytes empty{nullptr, 0};
    const xrack_bytes invalid{nullptr, 1};
    const auto current = bytes("current");
    const auto key = bytes("state-cas");
    require(xrack_state_store_compare_exchange(bytes(file), key, nullptr, &current) == -1);
    if (const char *tmp = std::getenv("TEST_TMPDIR")) {
        const auto directory = bytes(tmp);
        require(xrack_state_store_compare_exchange(directory, key, nullptr, &empty) == 1);
        require(xrack_state_store_compare_exchange(directory, key, nullptr, &current) == 0);
        require(xrack_state_store_compare_exchange(directory, key, &empty, &current) == 1);
        require(xrack_state_store_compare_exchange(directory, key, &empty, nullptr) == 0);
        require(xrack_state_store_compare_exchange(directory, key, &invalid, nullptr) == -1);
        require(xrack_state_store_compare_exchange(directory, key, &current, nullptr) == 1);
    }
    // An existing MLIR file cannot be used as a state directory.
    require(xrack_state_writer_new(bytes(file), bytes(""), 0) == nullptr);
    auto writer = xrack_state_writer_new(bytes(file), bytes("prefs"), 60000);
    require(writer != nullptr);
    auto snapshot = bytes("sample");
    require(xrack_state_writer_stage(writer, &snapshot, nullptr, nullptr) == -1);
    using Result = std::pair<int, std::string>;
    auto finish = [](void *context, int outcome, xrack_bytes error) {
        std::unique_ptr<std::promise<Result>> promise(static_cast<std::promise<Result> *>(context));
        promise->set_value({outcome, std::string(error.data, error.size)});
    };
    auto stage = [&](const xrack_bytes *value) {
        auto promise = std::make_unique<std::promise<Result>>();
        auto result = promise->get_future();
        auto *context = promise.release();
        if (xrack_state_writer_stage(writer, value, finish, context) < 0) {
            delete context;
            throw std::runtime_error(xrack_last_error());
        }
        return result;
    };
    auto replaced = stage(nullptr);
    auto failed = stage(&snapshot);
    xrack_state_writer_drop(writer);
    require(replaced.get() == Result{0, ""});
    const auto [code, error] = failed.get();
    require(code == -1 && !error.empty());

    if (const char *tmp = std::getenv("TEST_TMPDIR")) {
        const auto directory = bytes(tmp);
        require(xrack_state_writer_new_guarded(directory, key, &invalid, 0) == nullptr);
        writer = xrack_state_writer_new_guarded(directory, key, nullptr, 0);
        require(writer != nullptr);
        require(stage(&empty).get() == Result{1, ""});
        require(stage(&snapshot).get() == Result{1, ""});
        require(xrack_state_store_save(directory, key, current) == 0);
        require(stage(nullptr).get().first == -2);
        // An already conflicted writer must also reject the next inline stage.
        require(stage(&snapshot).get().first == -2);
        xrack_state_writer_drop(writer);
        require(xrack_state_store_compare_exchange(directory, key, &current, nullptr) == 1);
    }
}

int main(int argc, char **argv) {
    try {
        require(argc == 2 || (argc == 3 && std::string_view(argv[2]) == "--embedded"));
        check_calendar_values();
        check_color_schemes();
        check_observation_lifetime(argv[1]);
        check_state_write_failures(argv[1]);
        probe::HostProbe ui(argv[1]);
        probe::SearchRow row{"XRack", {"Shenzhen", {"desktop", "UI"}}, 0.75};
        xrack::Point3D target{};
        auto aim = ui.connect_aimed([&](xrack::Point3D point) { target = point; });
        ui.invoke_aim({1.25, -2.5});
        require(target.x == 1.25 && target.y == 0 && target.z == -2.5);
        int total = 0;
        auto a = ui.connect_selected([&](probe::SearchRow item, int64_t index) {
            if (item.place.name == row.place.name) total += static_cast<int>(index);
        });
        {
            auto b = ui.connect_selected([&](probe::SearchRow, int64_t) { total += 10; });
            ui.invoke_select(row, 2);
            require(total == 12 && b.is_connected());
        }
        ui.invoke_select(row, 3);
        a.disconnect();
        a.disconnect();
        ui.invoke_select(row, 5);
        require(total == 15 && !a.is_connected());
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
