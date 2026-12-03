#ifndef XRACK_HOST_HPP
#define XRACK_HOST_HPP

#include <xrack/task.hpp>

#include <array>
#include <initializer_list>
#include <stdexcept>
#include <string>
#include <string_view>

namespace xrack {
namespace detail {

inline xrack_bytes bytes(std::string_view value) { return {value.data(), value.size()}; }

inline void check(int status) {
    if (status != 0) throw std::runtime_error(xrack_last_error());
}

} // namespace detail

struct Length { double pixels; };
struct Color { uint32_t rgba; };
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

class Component {
public:
    Component(std::string_view path, std::string_view name, std::string_view schema)
        : handle_(open(path, name, schema), xrack_close) {
        if (!handle_) throw std::runtime_error(xrack_last_error());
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
        auto *context = new Handler(std::move(handler));
        detail::check(xrack_on(
            handle_.get(), detail::bytes(name),
            [](void *user, const xrack_value *const *args, size_t count, xrack_value **result) {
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
            },
            context, [](void *user) { delete static_cast<Handler *>(user); }));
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
    static xrack_component* open(std::string_view path, std::string_view name, std::string_view schema) {
        if (xrack_host_abi_version() != XRACK_HOST_ABI_VERSION) {
            throw std::runtime_error("XRack host ABI differs from the C++ headers");
        }
        return xrack_open(detail::bytes(path), detail::bytes(name), detail::bytes(schema));
    }

    std::unique_ptr<xrack_component, decltype(&xrack_close)> handle_;
    std::shared_ptr<detail::Tasks> tasks_ = std::make_shared<detail::Tasks>();
};

inline void quit_window() { detail::check(xrack_quit_window()); }

} // namespace xrack
#endif
