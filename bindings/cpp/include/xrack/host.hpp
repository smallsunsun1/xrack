#ifndef XRACK_HOST_HPP
#define XRACK_HOST_HPP

#include <xrack/task.hpp>

#include <array>
#include <chrono>
#include <initializer_list>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

namespace xrack {
namespace detail {

inline xrack_bytes bytes(std::string_view value) { return {value.data(), value.size()}; }

inline void check(int status) {
    if (status != 0) throw std::runtime_error(xrack_last_error());
}

inline void check_collection(const xrack_value* value, std::string_view expected) {
    xrack_bytes actual{};
    check(xrack_collection_type(value, &actual));
    if (std::string_view(actual.data, actual.size) != expected) {
        throw std::runtime_error("XRack collection type mismatch, expected " + std::string(expected));
    }
}

} // namespace detail

using Point2D = xrack_point2d_fields;
using Point3D = xrack_point3d_fields;
struct Length { double pixels; };
struct Color { uint32_t rgba; };

struct Date {
    int64_t year = 1970;
    int64_t month = 1;
    int64_t day = 1;
    bool operator==(const Date&) const = default;
};

struct Time {
    int64_t hour = 0;
    int64_t minute = 0;
    int64_t second = 0;
    bool operator==(const Time&) const = default;
};

enum class ColorScheme : int32_t { System = 0, Light = 1, Dark = 2 };
using BorrowedValue = const xrack_value*;

class Value {
public:
    explicit Value(xrack_value *value) : value_(value, xrack_value_drop) {
        if (!value) throw std::runtime_error(xrack_last_error());
    }
    BorrowedValue get() const noexcept { return value_.get(); }
    xrack_value* release() noexcept { return value_.release(); }
private:
    std::unique_ptr<xrack_value, decltype(&xrack_value_drop)> value_;
};

template<class T> struct Codec;

#define XRACK_SCALAR(type, name, make, read)                          \
template<> struct Codec<type> {                                      \
    static constexpr std::string_view type_name = name;              \
    static Value encode(type value) { return Value(make(value)); }   \
    static type decode(BorrowedValue value) {                         \
        type out{}; detail::check(read(value, &out)); return out;     \
    }                                                                \
};
XRACK_SCALAR(int64_t, "int", xrack_int, xrack_read_int)
XRACK_SCALAR(double, "float", xrack_float, xrack_read_float)
XRACK_SCALAR(Point2D, "point2d", xrack_point2d, xrack_read_point2d)
XRACK_SCALAR(Point3D, "point3d", xrack_point3d, xrack_read_point3d)
#undef XRACK_SCALAR

template<> struct Codec<bool> {
    static Value encode(bool v) { return Value(xrack_bool(v)); }
    static bool decode(BorrowedValue v) {
        uint8_t out{}; detail::check(xrack_read_bool(v, &out)); return out != 0;
    }
};
template<> struct Codec<Length> {
    static Value encode(Length v) { return Value(xrack_length(v.pixels)); }
    static Length decode(BorrowedValue v) {
        Length out{}; detail::check(xrack_read_length(v, &out.pixels)); return out;
    }
};
template<> struct Codec<Color> {
    static Value encode(Color v) { return Value(xrack_color(v.rgba)); }
    static Color decode(BorrowedValue v) {
        Color out{}; detail::check(xrack_read_color(v, &out.rgba)); return out;
    }
};
template<> struct Codec<Date> {
    static constexpr std::string_view type_name = "Date";
    static Value encode(Date v) { return Value(xrack_date({v.year, v.month, v.day})); }
    static Date decode(BorrowedValue v) {
        xrack_date_fields out{};
        detail::check(xrack_read_date(v, &out));
        return {out.year, out.month, out.day};
    }
};
template<> struct Codec<Time> {
    static Value encode(Time v) { return Value(xrack_time({v.hour, v.minute, v.second})); }
    static Time decode(BorrowedValue v) {
        xrack_time_fields out{};
        detail::check(xrack_read_time(v, &out));
        return {out.hour, out.minute, out.second};
    }
};
template<> struct Codec<ColorScheme> {
    static Value encode(ColorScheme v) { return Value(xrack_color_scheme(static_cast<int32_t>(v))); }
    static ColorScheme decode(BorrowedValue v) {
        int32_t out{};
        detail::check(xrack_read_color_scheme(v, &out));
        return static_cast<ColorScheme>(out);
    }
};
template<> struct Codec<std::string> {
    static constexpr std::string_view type_name = "string";
    static Value encode(std::string_view v) { return Value(xrack_string(detail::bytes(v))); }
    static std::string decode(BorrowedValue v) {
        xrack_bytes out{}; detail::check(xrack_read_string(v, &out));
        return std::string(out.data, out.size);
    }
};

template<class T> struct Codec<std::vector<T>> {
    static Value encode(const std::vector<T>& items) {
        std::vector<Value> values;
        std::vector<BorrowedValue> pointers;
        values.reserve(items.size());
        pointers.reserve(items.size());
        for (const auto& item : items) {
            values.push_back(Codec<T>::encode(item));
            pointers.push_back(values.back().get());
        }
        return Value(xrack_list(detail::bytes(Codec<T>::type_name), pointers.data(), pointers.size()));
    }
    static std::vector<T> decode(BorrowedValue value) {
        detail::check_collection(value, Codec<T>::type_name);
        size_t length{};
        detail::check(xrack_list_length(value, &length));
        std::vector<T> result;
        result.reserve(length);
        for (size_t i = 0; i < length; ++i) {
            auto item = Value(xrack_list_at(value, i));
            result.push_back(Codec<T>::decode(item.get()));
        }
        return result;
    }
};

inline Value record(std::string_view type, std::initializer_list<std::string_view> names,
                    std::initializer_list<Value> values) {
    if (names.size() != values.size()) throw std::logic_error("record field count mismatch");
    std::vector<xrack_bytes> fields;
    std::vector<BorrowedValue> pointers;
    for (auto name : names) fields.push_back(detail::bytes(name));
    for (const auto& value : values) pointers.push_back(value.get());
    return Value(xrack_record(detail::bytes(type), fields.data(), pointers.data(), pointers.size()));
}

template<class T> T field(BorrowedValue record, std::string_view name) {
    auto value = Value(xrack_field(record, detail::bytes(name)));
    return Codec<T>::decode(value.get());
}

class Connection {
public:
    explicit Connection(xrack_connection* value) : handle_(value, xrack_disconnect) {
        if (!handle_) throw std::runtime_error(xrack_last_error());
    }
    void disconnect() noexcept { handle_.reset(); }
    bool is_connected() const noexcept { return handle_ && xrack_connection_active(handle_.get()); }
private:
    std::unique_ptr<xrack_connection, decltype(&xrack_disconnect)> handle_;
};

using RowKey = xrack_model_row_key;

/// Resolve the current model on each operation. A saved row key follows
/// moves within that model and expires on removal or replacement.
template<class Row, bool Writable>
class RecordModel {
public:
    size_t size() const {
        size_t result{};
        detail::check(xrack_record_model_length(owner().get(), detail::bytes(name_), &result));
        return result;
    }
    Row at(size_t index) const {
        auto row = Value(xrack_record_model_row(owner().get(), detail::bytes(name_), index));
        return Codec<Row>::decode(row.get());
    }
    RowKey key(size_t index) const {
        RowKey result{};
        detail::check(xrack_record_model_key(owner().get(), detail::bytes(name_), index, &result));
        return result;
    }
    std::optional<size_t> index_of(RowKey key) const {
        size_t index{};
        auto status = xrack_record_model_index_of_key(owner().get(), detail::bytes(name_), key, &index);
        if (status < 0) detail::check(status);
        if (!status) return std::nullopt;
        return index;
    }
    void insert(size_t index, const Row& row) const requires Writable {
        auto value = Codec<Row>::encode(row);
        edit(0, index, 0, value.get());
    }
    void append(const Row& row) const requires Writable { insert(size(), row); }
    void replace(size_t index, const Row& row) const requires Writable {
        auto value = Codec<Row>::encode(row);
        edit(1, index, 0, value.get());
    }
    void remove(size_t index) const requires Writable { edit(2, index, 0, nullptr); }
    void move(size_t from, size_t to) const requires Writable { edit(3, from, to, nullptr); }
private:
    friend class Component;
    RecordModel(const std::shared_ptr<xrack_component>& owner, std::string_view name)
        : owner_(owner), name_(name) {}
    std::shared_ptr<xrack_component> owner() const {
        auto component = owner_.lock();
        if (!component) throw std::runtime_error("XRack component was closed");
        return component;
    }
    void edit(uint32_t action, size_t index, size_t destination, BorrowedValue row) const {
        detail::check(xrack_record_model_edit(owner().get(), detail::bytes(name_), action,
                                               index, destination, row));
    }
    std::weak_ptr<xrack_component> owner_;
    std::string name_;
};

class Component {
public:
    Component(const Component&) = delete;
    Component& operator=(const Component&) = delete;
    Component(Component&&) noexcept = default;
    Component& operator=(Component&&) noexcept = default;
    Component(std::string_view path, std::string_view name, std::string_view schema)
        : handle_(open(path, name, schema), xrack_close) {}

    template<class Row, bool Writable>
    RecordModel<Row, Writable> record_model(std::string_view name) const {
        return RecordModel<Row, Writable>(handle_, name);
    }

    void run() {
        int status = xrack_run(handle_.get());
        tasks_->cancel();
        tasks_->check();
        detail::check(status);
    }

    template<class T> T get(std::string_view name) const {
        auto value = Value(xrack_get(handle_.get(), detail::bytes(name)));
        return Codec<T>::decode(value.get());
    }

    template<class T> void set(std::string_view name, const T& value) {
        auto encoded = Codec<T>::encode(value);
        detail::check(xrack_set(handle_.get(), detail::bytes(name), encoded.get()));
    }

    template<class Result, class... Args> Result invoke(std::string_view name, const Args&... args) {
        const std::array<Value, sizeof...(Args)> values{Codec<Args>::encode(args)...};
        std::array<BorrowedValue, sizeof...(Args)> pointers{};
        for (size_t i = 0; i < values.size(); ++i) pointers[i] = values[i].get();
        xrack_value *result = nullptr;
        detail::check(xrack_invoke(handle_.get(), detail::bytes(name), pointers.data(), pointers.size(), &result));
        if constexpr (!std::is_void_v<Result>) {
            auto owned = Value(result);
            return Codec<Result>::decode(owned.get());
        } else {
            xrack_value_drop(result);
        }
    }

    template<class Result, class... Args>
    void on(std::string_view name, std::function<Result(Args...)> handler) {
        using Handler = decltype(handler);
        detail::check(xrack_on(handle_.get(), detail::bytes(name), dispatch<Result, Args...>(),
            new Handler(std::move(handler)), [](void *user) { delete static_cast<Handler *>(user); }));
    }

    template<class... Args>
    [[nodiscard]] Connection connect(std::string_view name, std::function<void(Args...)> handler) {
        using Handler = decltype(handler);
        return Connection(xrack_connect(handle_.get(), detail::bytes(name), dispatch<void, Args...>(),
            new Handler(std::move(handler)), [](void *user) { delete static_cast<Handler *>(user); }));
    }

    template<class... Args>
    void on_async(std::string_view name, std::function<Task(Args...)> handler) {
        auto owned = std::make_shared<decltype(handler)>(std::move(handler));
        std::function<void(Args...)> dispatch = [tasks = std::weak_ptr(tasks_), owned](Args... args) {
            if (auto active = tasks.lock()) {
                active->start((*owned)(std::move(args)...), owned);
                active->check();
            }
        };
        on<void, Args...>(name, std::move(dispatch));
    }

private:
    template<class Result, class... Args>
    static xrack_handler_fn dispatch() {
        using Handler = std::function<Result(Args...)>;
        return [](void *user, const xrack_value *const *args, size_t count, xrack_value **result) {
            try {
                if (count != sizeof...(Args)) throw std::runtime_error("callback argument count mismatch");
                auto& call = *static_cast<Handler *>(user);
                [&]<size_t... I>(std::index_sequence<I...>) {
                    if constexpr (std::is_void_v<Result>) {
                        call(Codec<Args>::decode(args[I])...);
                    } else {
                        *result = Codec<Result>::encode(call(Codec<Args>::decode(args[I])...)).release();
                    }
                }(std::index_sequence_for<Args...>{});
                return 0;
            } catch (const std::exception& error) {
                xrack_set_error(detail::bytes(error.what()));
            } catch (...) {
                xrack_set_error(detail::bytes("C++ callback threw an unknown exception"));
            }
            return -1;
        };
    }

    friend class EmbeddedView;
    static xrack_component* open(std::string_view path, std::string_view name, std::string_view schema) {
        if (xrack_host_abi_version() != XRACK_HOST_ABI_VERSION) {
            throw std::runtime_error("XRack host ABI differs from the C++ headers");
        }
        auto* component = xrack_open(detail::bytes(path), detail::bytes(name), detail::bytes(schema));
        if (!component) throw std::runtime_error(xrack_last_error());
        return component;
    }

    std::shared_ptr<xrack_component> handle_;
    std::shared_ptr<detail::Tasks> tasks_ = std::make_shared<detail::Tasks>();
};

class Bitmap {
public:
    explicit Bitmap(xrack_bitmap* bitmap) : handle_(bitmap, xrack_bitmap_drop) {
        if (!handle_) throw std::runtime_error(xrack_last_error());
        xrack_bytes pixels{};
        detail::check(xrack_bitmap_read(handle_.get(), &width_, &height_, &pixels));
        rgba_ = {reinterpret_cast<const uint8_t*>(pixels.data), pixels.size};
    }

    uint32_t width() const { return width_; }
    uint32_t height() const { return height_; }
    std::span<const uint8_t> rgba() const { return rgba_; }

private:
    std::unique_ptr<xrack_bitmap, decltype(&xrack_bitmap_drop)> handle_;
    uint32_t width_ = 0;
    uint32_t height_ = 0;
    std::span<const uint8_t> rgba_;
};

class EmbeddedView {
public:
    enum class Pointer { Move, Down, Up, Cancel, Leave };
    enum class Composition { Begin, Update, Commit, Cancel };
    struct Rect { float x, y, width, height; };

    EmbeddedView(const Component& component, uint32_t width, uint32_t height, float scale = 1)
        : handle_(xrack_view_new(component.handle_.get(), width, height, scale), xrack_view_drop) {
        if (!handle_) throw std::runtime_error(xrack_last_error());
    }

    void resize(uint32_t width, uint32_t height, float scale = 1) {
        detail::check(xrack_view_resize(handle_.get(), width, height, scale));
    }
    Bitmap render() { return Bitmap(xrack_view_render(handle_.get())); }
    bool pointer(Pointer phase, float x = 0, float y = 0) {
        return handled(xrack_view_pointer(handle_.get(), static_cast<uint32_t>(phase), x, y));
    }
    void wheel(float x, float y, double delta_x, double delta_y) {
        detail::check(xrack_view_wheel(handle_.get(), x, y, delta_x, delta_y));
    }
    bool key(std::string_view key, std::string_view text = {}, uint32_t modifiers = 0,
             bool pressed = true, bool repeat = false) {
        return handled(xrack_view_key(handle_.get(), detail::bytes(key), detail::bytes(text),
                                      modifiers, pressed, repeat));
    }
    void focus(bool focused) { detail::check(xrack_view_focus(handle_.get(), focused)); }
    std::optional<Rect> ime_area() {
        Rect area{};
        if (handled(xrack_view_ime_area(handle_.get(), &area.x, &area.y, &area.width, &area.height)))
            return area;
        return std::nullopt;
    }
    bool composition(Composition phase, uint64_t id, std::string_view text = {}) {
        return handled(xrack_view_composition(handle_.get(), static_cast<uint32_t>(phase),
                                                id, detail::bytes(text)));
    }
    std::optional<std::chrono::duration<double>> next_frame_delay() {
        double seconds{};
        if (handled(xrack_view_next_frame(handle_.get(), &seconds)))
            return std::chrono::duration<double>(seconds);
        return std::nullopt;
    }

private:
    static bool handled(int status) {
        if (status < 0) detail::check(status);
        return status > 0;
    }
    std::unique_ptr<xrack_view, decltype(&xrack_view_drop)> handle_;
};

inline void quit_window() { detail::check(xrack_quit_window()); }

} // namespace xrack
#endif
