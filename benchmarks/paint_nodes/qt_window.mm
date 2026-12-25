#import <Metal/Metal.h>
// Standalone Qt Quick threaded-loop probe. Keep the real Qt swap chain, vsync
// and frame scheduling. frameSwapped alone does not give a display timestamp.
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickWindow>
#include <QThread>
#include <QTimer>
#import <QuartzCore/CAMetalLayer.h>
#include <array>
#include <atomic>
#include <iostream>
#import <objc/runtime.h>

namespace {
struct Sample {
    double update = 0;
    double swapped = 0;
    std::atomic<double> displayed{0};
};
std::array<Sample, 160> frames;
thread_local id<CAMetalDrawable> drawable = nil;
using Acquire = id<CAMetalDrawable> (*)(CAMetalLayer *, SEL);
Acquire original = nullptr;

id<CAMetalDrawable> observe(CAMetalLayer *layer, SEL sel) {
    // Borrowed until afterRendering, while Qt owns the current drawable.
    drawable = original(layer, sel);
    return drawable;
}

// Qt 6.6 does not expose the drawable through QSGRendererInterface. Observe
// acquisitions only in this single-window benchmark process, never in XRack.
class AcquisitionProbe {
    Method method = class_getInstanceMethod([CAMetalLayer class], @selector(nextDrawable));

  public:
    AcquisitionProbe() {
        original = reinterpret_cast<Acquire>(method_getImplementation(method));
        method_setImplementation(method, reinterpret_cast<IMP>(&observe));
    }
    ~AcquisitionProbe() { method_setImplementation(method, reinterpret_cast<IMP>(original)); }
};
} // namespace

extern "C" void startLocalClicks();

class ScrollWindow final : public QQuickWindow {
  public:
    std::function<void()> advance;
    void mouseReleaseEvent(QMouseEvent *event) override {
        if (advance)
            advance();
        QQuickWindow::mouseReleaseEvent(event);
    }
};

int main(int argc, char **argv) {
    qputenv("QSG_RENDER_LOOP", "threaded");
    QGuiApplication app(argc, argv);
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Metal);
    AcquisitionProbe observer;
    QQmlEngine engine;
    QQmlComponent component(&engine);
    component.setData(R"(import QtQuick
ListView {
    width: 512; height: 288; clip: true; model: 1000
    delegate: Rectangle {
        required property int index
        width: 512; height: 24
        color: index % 2 === 0 ? "#263750" : "#304565"
        Text { x: 8; y: 2; color: "white"; font.pixelSize: 14; text: "History " + parent.index }
    }
})",
                      QUrl());
    std::unique_ptr<QObject> root(component.create());
    if (!root) {
        std::cerr << component.errorString().toStdString();
        return 1;
    }
    ScrollWindow window;
    const bool input = app.arguments().contains("--input");
    const int target = input ? 64 : int(frames.size());
    window.setTitle("Qt Quick · List rendering probe");
    window.resize(512, 288);
    qobject_cast<QQuickItem *>(root.get())->setParentItem(window.contentItem());
    int update = 0;
    int frame = -1;
    std::atomic<int> swaps{0};
    std::atomic<bool> threaded{false};
    std::atomic<int> width{0}, height{0};
    auto advance = [&] {
        if (update == target)
            return;
        frames[update].update = CACurrentMediaTime();
        root->setProperty("contentY", 24 * (update + int(input)));
        ++update;
    };
    if (input) {
        window.advance = advance;
        startLocalClicks();
    } else {
        QObject::connect(&window, &QQuickWindow::afterAnimating, &window, advance);
    }
    QObject::connect(
        &window, &QQuickWindow::beforeSynchronizing, &window,
        [&] {
            // The GUI thread is blocked at the Qt scene graph synchronization point.
            frame = update - 1;
            if (frame >= 0 && frames[frame].swapped != 0)
                frame = -1;
            threaded = QThread::currentThread() != app.thread();
        },
        Qt::DirectConnection);
    QObject::connect(
        &window, &QQuickWindow::afterRendering, &window,
        [&] {
            if (frame < 0 || !drawable)
                return;
            const int index = frame;
            width = int(drawable.texture.width);
            height = int(drawable.texture.height);
            [drawable addPresentedHandler:^(id<MTLDrawable> d) {
              frames[index].displayed = d.presentedTime;
            }];
            drawable = nil;
        },
        Qt::DirectConnection);
    QObject::connect(
        &window, &QQuickWindow::frameSwapped, &window,
        [&] {
            if (frame < 0)
                return;
            frames[frame].swapped = CACurrentMediaTime();
            ++swaps;
        },
        Qt::DirectConnection);
    QObject::connect(
        &window, &QQuickWindow::frameSwapped, &window,
        [&] {
            if (update == target)
                QTimer::singleShot(120, &app, &QCoreApplication::quit);
            else if (!input)
                window.update();
        },
        Qt::QueuedConnection);
    QTimer::singleShot(15000, &app, &QCoreApplication::quit);
    window.show();
    window.requestActivate();
    app.exec();
    window.hide();
    QJsonArray samples;
    for (int i = 0; i < target; ++i) {
        const auto &f = frames[i];
        samples.append(QJsonArray{f.update, f.swapped, f.displayed.load()});
    }
    QJsonObject report{
        {"qt", qVersion()},      {"width", width.load()},       {"height", height.load()},
        {"swaps", swaps.load()}, {"threaded", threaded.load()}, {"frames", samples}};
    std::cout << QJsonDocument(report).toJson(QJsonDocument::Compact).constData() << '\n';
    return 0;
}
