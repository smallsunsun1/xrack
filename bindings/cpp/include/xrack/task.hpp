#ifndef XRACK_TASK_HPP
#define XRACK_TASK_HPP

#include <xrack/host.h>

#include <algorithm>
#include <chrono>
#include <coroutine>
#include <exception>
#include <functional>
#include <memory>
#include <optional>
#include <stdexcept>
#include <thread>
#include <type_traits>
#include <utility>
#include <vector>

namespace xrack {
namespace detail {

template<class Job> int try_post(Job job) {
    auto *context = new Job(std::move(job));
    return xrack_post(
        [](void *user) { (*static_cast<Job *>(user))(); }, context,
        [](void *user) { delete static_cast<Job *>(user); });
}

template<class Job> void post(Job job) {
    if (try_post(std::move(job)) != 0) throw std::runtime_error(xrack_last_error());
}

struct ActiveTask;

} // namespace detail

/// A lazy C++20 coroutine owned by its component on the UI thread.
class Task {
public:
    struct promise_type {
        std::weak_ptr<detail::ActiveTask> owner;
        std::exception_ptr error;

        Task get_return_object() noexcept {
            return Task(std::coroutine_handle<promise_type>::from_promise(*this));
        }
        std::suspend_always initial_suspend() const noexcept { return {}; }
        std::suspend_always final_suspend() const noexcept { return {}; }
        void return_void() const noexcept {}
        void unhandled_exception() noexcept { error = std::current_exception(); }
    };

    Task(Task&& other) noexcept : handle_(std::exchange(other.handle_, {})) {}
    Task(const Task&) = delete;
    ~Task() { if (handle_) handle_.destroy(); }

private:
    explicit Task(std::coroutine_handle<promise_type> handle) noexcept : handle_(handle) {}
    friend struct detail::ActiveTask;
    std::coroutine_handle<promise_type> handle_;
};

namespace detail {

struct ActiveTask {
    std::coroutine_handle<Task::promise_type> handle;
    std::shared_ptr<std::exception_ptr> failure;
    std::shared_ptr<void> keep_alive;

    ActiveTask(Task task, std::shared_ptr<std::exception_ptr> failure)
        : handle(std::exchange(task.handle_, {})), failure(std::move(failure)) {}
    ~ActiveTask() { if (handle) handle.destroy(); }

    void resume() noexcept {
        if (!handle) return;
        handle.resume();
        if (!handle.done()) return;
        auto error = handle.promise().error;
        std::exchange(handle, {}).destroy();
        keep_alive.reset();
        if (error && !*failure) {
            *failure = error;
            xrack_quit_window();
        }
    }
};

class Tasks {
public:
    void start(Task task, std::shared_ptr<void> keep_alive = {}) {
        std::erase_if(active_, [](const auto& current) { return !current->handle; });
        auto current = std::make_shared<ActiveTask>(std::move(task), failure_);
        current->handle.promise().owner = current;
        current->keep_alive = std::move(keep_alive);
        active_.push_back(current);
        current->resume();
    }

    void cancel() noexcept { active_.clear(); }

    void check() {
        if (auto error = std::exchange(*failure_, {})) std::rethrow_exception(error);
    }

private:
    std::vector<std::shared_ptr<ActiveTask>> active_;
    std::shared_ptr<std::exception_ptr> failure_ = std::make_shared<std::exception_ptr>();
};

} // namespace detail

/// Suspend until the next XRack UI turn.
struct NextUiTurn {
    bool await_ready() const noexcept { return false; }
    void await_suspend(std::coroutine_handle<Task::promise_type> handle) const {
        detail::post([owner = handle.promise().owner] {
            if (auto task = owner.lock()) task->resume();
        });
    }
    void await_resume() const noexcept {}
};
inline NextUiTurn next_ui_turn() noexcept { return {}; }

/// Run a function that owns only thread-safe data. Resume its awaiting
/// XRack coroutine on the UI thread. Closing the component drops delivery.
template<class Work> class Background {
    using Output = std::invoke_result_t<Work&>;
    static_assert(!std::is_void_v<Output> && !std::is_reference_v<Output>);
    struct Result {
        std::optional<Output> value;
        std::exception_ptr error;
    };

public:
    explicit Background(Work work) : work_(std::move(work)) {}
    bool await_ready() const noexcept { return false; }
    void await_suspend(std::coroutine_handle<Task::promise_type> handle) {
        std::thread([work = std::move(work_), result = result_, owner = handle.promise().owner]() mutable {
            try { result->value.emplace(std::invoke(work)); }
            catch (...) { result->error = std::current_exception(); }
            try {
                const auto continuation = [owner, result] {
                    if (auto task = owner.lock()) task->resume();
                };
                while (!owner.expired() && detail::try_post(continuation) == 1) {
                    std::this_thread::sleep_for(std::chrono::milliseconds(1));
                }
            } catch (...) {
                // The event loop may already have closed. The UI scope
                // owns and will destroy the suspended coroutine.
            }
        }).detach();
    }
    Output await_resume() {
        if (result_->error) std::rethrow_exception(result_->error);
        return std::move(result_->value.value());
    }

private:
    Work work_;
    std::shared_ptr<Result> result_ = std::make_shared<Result>();
};

template<class Work> auto background(Work work) { return Background<Work>(std::move(work)); }

} // namespace xrack
#endif
