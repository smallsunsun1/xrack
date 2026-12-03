#include <xrack/task.hpp>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdlib>
#include <deque>
#include <mutex>

namespace {
struct Job {
    xrack_job_fn run;
    void* context;
    xrack_drop_fn drop;
};
std::mutex mutex;
std::condition_variable ready;
std::deque<Job> queue;
std::atomic_bool queue_full = false;

void require(bool condition) {
    if (!condition) std::abort();
}

void next() {
    std::unique_lock lock(mutex);
    require(ready.wait_for(lock, std::chrono::seconds(5), [] { return !queue.empty(); }));
    auto job = queue.front();
    queue.pop_front();
    lock.unlock();
    job.run(job.context);
    job.drop(job.context);
}

xrack::Task search(std::thread::id ui, bool& done) {
    co_await xrack::next_ui_turn();
    require(std::this_thread::get_id() == ui);
    auto value = co_await xrack::background([ui] {
        require(std::this_thread::get_id() != ui);
        return 42;
    });
    require(std::this_thread::get_id() == ui && value == 42);
    done = true;
}

xrack::Task suspended(bool& resumed) {
    co_await xrack::next_ui_turn();
    resumed = true;
}

xrack::Task failing() {
    co_await xrack::next_ui_turn();
    throw std::runtime_error("task error");
}
} // namespace

extern "C" int xrack_post(xrack_job_fn job, void* data, xrack_drop_fn drop) {
    if (queue_full.exchange(false)) {
        drop(data);
        return 1;
    }
    const std::lock_guard lock(mutex);
    queue.push_back({job, data, drop});
    ready.notify_one();
    return 0;
}

extern "C" int xrack_quit_window() { return 0; }
extern "C" const char* xrack_last_error() { return "test dispatcher failure"; }

int main() {
    xrack::detail::Tasks tasks;
    bool done = false;
    tasks.start(search(std::this_thread::get_id(), done));
    require(!done);
    queue_full = true;
    next();
    require(!done);
    next();
    require(done);

    bool resumed = false;
    tasks.start(suspended(resumed));
    tasks.cancel();
    next();
    require(!resumed);

    tasks.start(failing());
    next();
    bool reported = false;
    try { tasks.check(); } catch (const std::runtime_error&) { reported = true; }
    require(reported);
}
