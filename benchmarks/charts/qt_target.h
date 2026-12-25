#pragma once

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

inline QJsonObject stats(std::vector<double> times) {
    std::ranges::sort(times);
    const auto at = [&times](size_t percentile) {
        return times[(percentile * times.size() + 99) / 100 - 1];
    };
    return {{"p50", at(50)}, {"p95", at(95)}};
}
