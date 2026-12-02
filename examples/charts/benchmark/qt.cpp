#include <QElapsedTimer>
#include <QFile>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickRenderControl>
#include <QQuickRenderTarget>
#include <QQuickWindow>
#include <QVariant>
#include <rhi/qrhi.h>

#include <algorithm>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <vector>

class Target {
public:
    Target() : window(&control) {
        const QSize size(512, 288);
        window.resize(size);
        window.setColor(Qt::white);
        if (!control.initialize() || !control.rhi() || control.rhi()->backend() != QRhi::Metal)
            throw std::runtime_error("Qt Quick failed to initialize Metal");
        auto *rhi = control.rhi();
        color.reset(rhi->newTexture(QRhiTexture::RGBA8, size, 1,
                                    QRhiTexture::RenderTarget | QRhiTexture::UsedAsTransferSource));
        depth.reset(rhi->newRenderBuffer(QRhiRenderBuffer::DepthStencil, size));
        if (!color->create() || !depth->create())
            throw std::runtime_error("failed to allocate offscreen attachments");
        target.reset(rhi->newTextureRenderTarget({QRhiColorAttachment(color.get()), depth.get()}));
        pass.reset(target->newCompatibleRenderPassDescriptor());
        target->setRenderPassDescriptor(pass.get());
        if (!target->create())
            throw std::runtime_error("failed to allocate offscreen target");
        window.setRenderTarget(QQuickRenderTarget::fromRhiRenderTarget(target.get()));
    }

    ~Target() {
        window.setRenderTarget(QQuickRenderTarget());
        control.invalidate();
    }

    double frame(QRhiReadbackResult *pixels = nullptr) {
        QElapsedTimer timer;
        timer.start();
        QCoreApplication::processEvents();
        control.polishItems();
        control.beginFrame();
        control.sync();
        control.render();
        if (pixels) {
            auto *batch = control.rhi()->nextResourceUpdateBatch();
            batch->readBackTexture(color.get(), pixels);
            control.commandBuffer()->resourceUpdate(batch);
        }
        const double encoded = timer.nsecsElapsed() / 1000000.0;
        control.endFrame();
        return encoded;
    }

    QQuickItem *content() const { return window.contentItem(); }

    void snapshot(const QString &path) {
        QRhiReadbackResult pixels;
        frame(&pixels);
        if (pixels.format != QRhiTexture::RGBA8 || pixels.pixelSize != QSize(512, 288))
            throw std::runtime_error("invalid Canvas snapshot");
        QFile out(path);
        if (!out.open(QIODevice::WriteOnly))
            throw std::runtime_error("failed to open snapshot output");
        if (control.rhi()->isYUpInFramebuffer()) {
            for (int row = 287; row >= 0; --row)
                if (out.write(pixels.data.constData() + row * 512 * 4, 512 * 4) != 512 * 4)
                    throw std::runtime_error("failed to write snapshot row");
        } else if (out.write(pixels.data) != pixels.data.size()) {
            throw std::runtime_error("failed to write snapshot");
        }
    }

private:
    QQuickRenderControl control;
    QQuickWindow window;
    std::unique_ptr<QRhiTexture> color;
    std::unique_ptr<QRhiRenderBuffer> depth;
    std::unique_ptr<QRhiTextureRenderTarget> target;
    std::unique_ptr<QRhiRenderPassDescriptor> pass;
};

QJsonObject stats(std::vector<double> times) {
    std::ranges::sort(times);
    const auto at = [&times](size_t percentile) {
        return times[(percentile * times.size() + 99) / 100 - 1];
    };
    return {{"p50", at(50)}, {"p95", at(95)}};
}

int run(const QStringList &args) {
    const QString scenario = args.value(2, "sparse");
    const QString shape = args.value(3, "rectangle");
    const int frames = args.value(4, "120").toInt();
    if (frames < 1 || (scenario != "sparse" && scenario != "rebuild" && scenario != "static")
        || (shape != "rectangle" && shape != "path") || args.size() < 2)
        throw std::runtime_error("usage: qt_canvas_benchmark Canvas.qml static|sparse|rebuild rectangle|path [frames] [rgba-output]");
    Target target;
    QQmlEngine engine;
    QQmlComponent component(&engine, QUrl::fromLocalFile(args[1]));
    std::unique_ptr<QObject> item(component.create());
    auto *canvas = qobject_cast<QQuickItem *>(item.get());
    if (!canvas) throw std::runtime_error(component.errorString().toStdString());
    canvas->setProperty("vectors", shape == "path");
    canvas->setParentItem(target.content());
    for (int index = 0; index < 12 && canvas->property("paints").toInt() == 0; ++index)
        target.frame();
    if (canvas->property("paints").toInt() == 0)
        throw std::runtime_error("Canvas did not paint during startup");
    std::vector<double> total, encode;
    const int warmup = 24;
    for (int frame = 0; frame < warmup + frames; ++frame) {
        const int before = canvas->property("paints").toInt();
        QElapsedTimer timer;
        timer.start();
        if (scenario != "static"
            && !QMetaObject::invokeMethod(canvas, scenario == "sparse" ? "updateOne" : "rebuild",
                                         Q_ARG(QVariant, QVariant(frame % 2 == 0))))
            throw std::runtime_error("Canvas update did not run");
        const auto recording = target.frame();
        const double elapsed = timer.nsecsElapsed() / 1000000.0;
        if (scenario != "static" && canvas->property("paints").toInt() == before)
            throw std::runtime_error("Canvas repaint did not complete in the measured frame");
        if (frame >= warmup) {
            total.push_back(elapsed);
            encode.push_back(recording);
        }
    }
    if (args.size() > 5)
        target.snapshot(args[5]);
    const QJsonObject report{
        {"backend", "qt-canvas"}, {"qt", qVersion()}, {"graphics", "Metal"},
        {"scenario", scenario}, {"shape", shape}, {"frames", frames},
        {"size", QJsonArray{512, 288}}, {"commands", canvas->property("commandCount").toInt()},
        {"stats", QJsonObject{{"total_ms", stats(total)}, {"frame_record_ms", stats(encode)}}},
    };
    std::cout << QJsonDocument(report).toJson(QJsonDocument::Compact).constData() << '\n';
    return 0;
}

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Metal);
    try { return run(app.arguments()); }
    catch (const std::exception &error) { std::cerr << error.what() << '\n'; return 1; }
}
