#include <QColor>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QHash>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMatrix3x3>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuaternion>
#include <QQuick3DInstancing>
#include <QQuickGraphicsConfiguration>
#include <QQuickItem>
#include <QQuickRenderControl>
#include <QQuickRenderTarget>
#include <QQuickWindow>
#include <QTimer>
#include <QVariant>
#include <QVector3D>
#include <rhi/qrhi.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <climits>
#include <cstring>
#include <memory>
#include <stdexcept>

#ifdef Q_OS_MACOS
#include "native_present.h"
#endif

namespace {

double millis(const QElapsedTimer &timer) {
  return static_cast<double>(timer.nsecsElapsed()) / 1'000'000.0;
}

QByteArray readFile(const QString &path) {
  QFile file(path);
  if (!file.open(QIODevice::ReadOnly))
    throw std::runtime_error(path.toStdString() + ": " +
                             file.errorString().toStdString());
  return file.readAll();
}

void writeFile(const QString &path, const QByteArray &data) {
  QFile file(path);
  if (!file.open(QIODevice::WriteOnly) || file.write(data) != data.size())
    throw std::runtime_error(path.toStdString() + ": " +
                             file.errorString().toStdString());
}

QVector3D vector(const QJsonValue &value) {
  const auto xyz = value.toArray();
  return {float(xyz.at(0).toDouble()), float(xyz.at(1).toDouble()),
          float(xyz.at(2).toDouble())};
}

QQuaternion rotation(const QJsonArray &axes) {
  const auto right = vector(axes.at(0));
  const auto up = vector(axes.at(1));
  const auto back = QVector3D::crossProduct(right, up);
  QMatrix3x3 basis;
  for (int row = 0; row < 3; ++row) {
    basis(row, 0) = right[row];
    basis(row, 1) = up[row];
    basis(row, 2) = back[row];
  }
  return QQuaternion::fromRotationMatrix(basis);
}

QObject *objectProperty(QObject *object, const char *name) {
  auto *value = object->property(name).value<QObject *>();
  if (!value)
    throw std::runtime_error(std::string("Missing QML object: ") + name);
  return value;
}

float srgb(float value) {
  return value <= 0.0031308f ? 12.92f * value
                             : 1.055f * std::pow(value, 1.0f / 2.4f) - 0.055f;
}

void updateLight(QObject *light, const QJsonObject &frame) {
  const auto radiance = vector(frame.value("radiance"));
  const auto brightness =
      std::max({radiance.x(), radiance.y(), radiance.z(), 0.001f});
  light->setProperty("brightness", brightness);
  light->setProperty("color",
                     QColor::fromRgbF(srgb(radiance.x() / brightness),
                                      srgb(radiance.y() / brightness),
                                      srgb(radiance.z() / brightness)));
  light->setProperty("rotation",
                     QQuaternion::rotationTo(QVector3D(0, 0, 1),
                                             vector(frame.value("toward"))));
}

class ReplayCamera {
public:
  ReplayCamera(QQuickItem *view, QObject *perspective, QObject *orthographic,
               int height)
      : m_view(view), m_perspective(perspective), m_orthographic(orthographic),
        m_height(height) {}

  void apply(const QJsonObject &camera) {
    if (camera == m_previous)
      return;
    m_previous = camera;
    const double orthoHeight = camera.value("ortho_height").toDouble();
    auto *active = orthoHeight > 0.0 ? m_orthographic : m_perspective;
    if (orthoHeight > 0.0) {
      const double magnification = m_height / orthoHeight;
      active->setProperty("horizontalMagnification", magnification);
      active->setProperty("verticalMagnification", magnification);
    } else {
      active->setProperty("fieldOfView", camera.value("fov").toDouble());
    }
    if (active != m_active) {
      if (!m_view->setProperty("camera", QVariant::fromValue(active)))
        throw std::runtime_error("Failed to set the active camera");
      m_active = active;
    }
    active->setProperty("position", vector(camera.value("position")));
    active->setProperty("rotation", rotation(camera.value("axes").toArray()));
    active->setProperty("clipNear", camera.value("near").toDouble());
    active->setProperty("clipFar", camera.value("far").toDouble());
  }

private:
  QQuickItem *m_view;
  QObject *m_perspective;
  QObject *m_orthographic;
  int m_height;
  QJsonObject m_previous;
  QObject *m_active = nullptr;
};

std::array<QVector4D, 3> affineRows(const QJsonValue &value) {
  const auto rows = value.toArray();
  if (rows.size() != 3)
    throw std::runtime_error("Expected a 3x4 replay transform");
  std::array<QVector4D, 3> result;
  for (int i = 0; i < 3; ++i) {
    const auto row = rows.at(i).toArray();
    if (row.size() != 4)
      throw std::runtime_error("Invalid replay transform row");
    result[i] = QVector4D(row[0].toDouble(), row[1].toDouble(),
                          row[2].toDouble(), row[3].toDouble());
  }
  return result;
}

void applyTransform(QObject *node, const QJsonValue &value) {
  const auto [a, b, c] = affineRows(value);
  const QVector3D x(a.x(), b.x(), c.x());
  const QVector3D y(a.y(), b.y(), c.y());
  const QVector3D z(a.z(), b.z(), c.z());
  const float orientation =
      QVector3D::dotProduct(QVector3D::crossProduct(x, y), z) < 0.0f ? -1.0f
                                                                     : 1.0f;
  const QVector3D scale(orientation * x.length(), y.length(), z.length());
  if (scale.x() == 0.0f || scale.y() == 0.0f || scale.z() == 0.0f)
    throw std::runtime_error("Singular replay transform");
  const auto nx = x / scale.x(), ny = y / scale.y(), nz = z / scale.z();
  if (std::abs(QVector3D::dotProduct(nx, ny)) > 0.0001f ||
      std::abs(QVector3D::dotProduct(nx, nz)) > 0.0001f ||
      std::abs(QVector3D::dotProduct(ny, nz)) > 0.0001f)
    throw std::runtime_error("Qt node replay requires an orthogonal transform");
  node->setProperty("position", QVector3D(a.w(), b.w(), c.w()));
  node->setProperty("scale", scale);
  node->setProperty("rotation", QQuaternion::fromAxes(nx, ny, nz));
}

class ReplayInstances : public QQuick3DInstancing {
public:
  explicit ReplayInstances(QQuick3DObject *parent)
      : QQuick3DInstancing(parent) {
    setDepthSortingEnabled(true);
  }

  void updateRows(const QJsonArray &objects) {
    QByteArray buffer;
    int count = 0;
    for (const auto value : objects) {
      const auto object = value.toObject();
      if (object.value("asset") != "vehicle")
        continue;
      const auto rows = affineRows(object.value("transform"));
      auto entry = calculateTableEntry({}, {1, 1, 1}, {},
                                       QColor(object.value("tint").toString()));
      entry.row0 = rows[0];
      entry.row1 = rows[1];
      entry.row2 = rows[2];
      buffer.append(reinterpret_cast<const char *>(&entry), sizeof(entry));
      ++count;
    }
    if (buffer != m_buffer) {
      m_buffer = std::move(buffer);
      m_count = count;
      markDirty();
    }
  }

protected:
  QByteArray getInstanceBuffer(int *count) override {
    *count = m_count;
    return m_buffer;
  }

private:
  QByteArray m_buffer;
  int m_count = 0;
};

class Pilot {
public:
  Pilot(QQuickItem *root, QQuickItem *view, const QJsonObject &trace,
        const QSize &size, bool instanceVehicles)
      : m_camera(view, objectProperty(root, "perspective"),
                 objectProperty(root, "orthographic"), size.height()),
        m_sun(objectProperty(root, "sun")),
        m_fill(objectProperty(root, "fill")) {
    if (trace.value("parking_cockpit").toBool()) {
      m_reviewHud = root;
      m_reviewProperty = "parkingState";
    } else if (trace.value("review_cockpit").toBool()) {
      m_reviewHud = root;
    }
    if (trace.value("scenario").toInt() == 0) {
      m_corridor = objectProperty(root, "corridor");
      for (const auto name : trace.value("names").toArray())
        m_objects.append(findObject(root, name.toString()));
    } else {
      if (instanceVehicles) {
        auto *prototype = findObject(root, "vehicle-prototype");
        auto *spatial = qobject_cast<QQuick3DObject *>(prototype);
        if (!spatial)
          throw std::runtime_error("Invalid instance prototype");
        m_instances = std::make_unique<ReplayInstances>(spatial);
        int parts = 0;
        for (auto *child : prototype->findChildren<QObject *>()) {
          if (child->metaObject()->indexOfProperty("instancing") < 0)
            continue;
          if (!child->setProperty(
                  "instancing",
                  QVariant::fromValue(
                      static_cast<QQuick3DInstancing *>(m_instances.get()))))
            throw std::runtime_error("Cannot bind Qt instance table");
          ++parts;
        }
        if (parts == 0)
          throw std::runtime_error("Vehicle prototype contains no model parts");
      }
      for (const auto value :
           trace.value("first").toObject().value("objects").toArray()) {
        const auto state = value.toObject();
        if (m_instances && state.value("asset") == "vehicle")
          continue;
        const auto id = state.value("id").toString();
        auto *node = findObject(root, id);
        m_scenarioObjects.insert(
            id, {node, {}, node->metaObject()->indexOfProperty("tint") >= 0});
      }
      if (trace.value("views").toInt() == 2) {
        auto *second =
            qobject_cast<QQuickItem *>(objectProperty(root, "secondary"));
        if (!second)
          throw std::runtime_error("Invalid second viewport");
        m_secondCamera = std::make_unique<ReplayCamera>(
            second, objectProperty(root, "secondPerspective"),
            objectProperty(root, "secondOrthographic"), size.height());
      }
    }
  }

  void apply(const QJsonObject &frame) {
    m_camera.apply(frame.value("camera").toObject());
    if (m_secondCamera)
      m_secondCamera->apply(frame.value("secondary").toObject());

    if (m_corridor) {
      const auto poses = frame.value("poses").toArray();
      if (poses.size() != m_objects.size())
        throw std::runtime_error("Unexpected number of poses");
      for (qsizetype index = 0; index < poses.size(); ++index) {
        const QJsonValue pose = poses.at(index);
        auto *object = m_objects.at(index);
        object->setProperty("visible", pose.isArray());
        if (pose.isArray())
          object->setProperty("position", vector(pose));
      }

      const auto route = frame.value("route").toArray();
      m_corridor->setProperty("leftWeight", route.at(0).toDouble());
      m_corridor->setProperty("rightWeight", route.at(1).toDouble());
    } else {
      const auto objects = frame.value("objects").toArray();
      if (m_instances)
        m_instances->updateRows(objects);
      int count = 0;
      const auto generation = ++m_generation;
      for (const auto value : objects) {
        const auto state = value.toObject();
        if (m_instances && state.value("asset") == "vehicle")
          continue;
        const auto id = state.value("id").toString();
        auto binding = m_scenarioObjects.find(id);
        if (binding == m_scenarioObjects.end())
          throw std::runtime_error("Unexpected scenario object: " +
                                   id.toStdString());
        ++count;
        auto *object = binding->node;
        binding->generation = generation;
        if (!binding->visible) {
          object->setProperty("visible", true);
          binding->visible = true;
        }
        const auto &previous = binding->state;
        if (state.value("transform") != previous.value("transform"))
          applyTransform(object, state.value("transform"));
        if (binding->tinted && state.value("tint") != previous.value("tint"))
          object->setProperty("tint", QColor(state.value("tint").toString()));
        binding->state = state;
      }
      // Keep the same scene node available for reacquisition. Nothing is
      // respawned or uploaded when a previously hidden ID returns.
      if (count != m_scenarioObjects.size()) {
        for (auto &binding : m_scenarioObjects) {
          if (binding.visible && binding.generation != generation) {
            binding.node->setProperty("visible", false);
            binding.visible = false;
          }
        }
      }
    }

    if (m_reviewHud) {
      const auto review = frame.value("review").toObject();
      if (review.isEmpty())
        throw std::runtime_error("Missing cockpit replay state");
      m_reviewHud->setProperty(m_reviewProperty, review.toVariantMap());
    }

    const auto lights = frame.value("lights").toArray();
    if (lights != m_lights) {
      if (lights.size() != 2)
        throw std::runtime_error("Expected two directional lights");
      updateLight(m_sun, lights.at(0).toObject());
      updateLight(m_fill, lights.at(1).toObject());
      m_lights = lights;
    }
  }

private:
  static QObject *findObject(QObject *root, const QString &id) {
    auto *object = root->findChild<QObject *>(id);
    if (!object)
      throw std::runtime_error("Missing scene node: " + id.toStdString());
    return object;
  }

  ReplayCamera m_camera;
  std::unique_ptr<ReplayCamera> m_secondCamera;
  QObject *m_sun;
  QObject *m_fill;
  QObject *m_corridor = nullptr;
  QQuickItem *m_reviewHud = nullptr;
  const char *m_reviewProperty = "review";
  quint64 m_generation = 0;
  QList<QObject *> m_objects;
  struct ScenarioObject {
    QObject *node;
    QJsonObject state;
    bool tinted;
    quint64 generation = 0;
    bool visible = true;
  };
  QHash<QString, ScenarioObject> m_scenarioObjects;
  std::unique_ptr<ReplayInstances> m_instances;
  QJsonArray m_lights;
};

class Offscreen {
public:
  Offscreen(QSize logicalSize, QSize pixelSize, int pixelRatio, bool diagnose)
      : m_window(&m_control), m_diagnose(diagnose) {
    QQuickGraphicsConfiguration configuration;
    configuration.setTimestamps(diagnose);
    m_window.setGraphicsConfiguration(configuration);
    m_window.resize(logicalSize);
    if (!m_control.initialize() || !m_control.rhi() ||
        m_control.rhi()->backend() != QRhi::Metal)
      throw std::runtime_error("Qt Quick failed to initialize Metal");
    if (!rhi()->supportedSampleCounts().contains(4))
      throw std::runtime_error("Qt Metal does not support 4x MSAA");
    m_texture.reset(rhi()->newTexture(QRhiTexture::RGBA8, pixelSize, 1,
                                      QRhiTexture::RenderTarget |
                                          QRhiTexture::UsedAsTransferSource));
    if (!m_texture->create())
      throw std::runtime_error("Failed to create the Qt Quick color target");
    m_depthStencil.reset(
        rhi()->newRenderBuffer(QRhiRenderBuffer::DepthStencil, pixelSize));
    if (!m_depthStencil->create())
      throw std::runtime_error(
          "Failed to create the Qt Quick depth-stencil buffer");
    const QRhiTextureRenderTargetDescription description(
        QRhiColorAttachment(m_texture.get()), m_depthStencil.get());
    m_target.reset(rhi()->newTextureRenderTarget(description));
    m_pass.reset(m_target->newCompatibleRenderPassDescriptor());
    m_target->setRenderPassDescriptor(m_pass.get());
    if (!m_target->create())
      throw std::runtime_error("Failed to create the Qt Quick render target");
    auto target = QQuickRenderTarget::fromRhiRenderTarget(m_target.get());
    target.setDevicePixelRatio(pixelRatio);
    m_window.setRenderTarget(target);
  }

  ~Offscreen() {
    m_window.setRenderTarget(QQuickRenderTarget());
    m_control.invalidate();
  }

  QRhi *rhi() const { return m_control.rhi(); }
  QQuickItem *content() const { return m_window.contentItem(); }

  void draw(QRhiReadbackResult *pixels = nullptr) {
    QElapsedTimer recording;
    if (m_diagnose)
      recording.start();
    m_control.polishItems();
    m_control.beginFrame();
    m_control.sync();
    m_control.render();
    if (pixels) {
      auto *batch = rhi()->nextResourceUpdateBatch();
      batch->readBackTexture(m_texture.get(), pixels);
      m_control.commandBuffer()->resourceUpdate(batch);
    }
    if (m_diagnose)
      m_recordMillis = millis(recording);
    m_control.endFrame();
  }

  double recordMillis() const { return m_recordMillis; }

  double gpuMillis() const {
    return m_control.commandBuffer()->lastCompletedGpuTime() * 1000.0;
  }

  void snapshot(const QString &path) {
    QRhiReadbackResult pixels;
    draw(&pixels);
    const auto lineBytes = pixels.pixelSize.width() * 4;
    const auto rows = pixels.pixelSize.height();
    if (pixels.format != QRhiTexture::RGBA8 || rows <= 0 ||
        pixels.data.size() != rows * lineBytes)
      throw std::runtime_error(
          "Unexpected format or size in Qt Quick texture readback");
    if (rhi()->isYUpInFramebuffer()) {
      QByteArray flipped;
      flipped.reserve(pixels.data.size());
      for (int row = rows - 1; row >= 0; --row)
        flipped.append(pixels.data.constData() + row * lineBytes, lineBytes);
      writeFile(path, flipped);
    } else {
      writeFile(path, pixels.data);
    }
  }

private:
  QQuickRenderControl m_control;
  QQuickWindow m_window;
  bool m_diagnose;
  double m_recordMillis = 0.0;
  std::unique_ptr<QRhiTexture> m_texture;
  std::unique_ptr<QRhiRenderBuffer> m_depthStencil;
  std::unique_ptr<QRhiRenderPassDescriptor> m_pass;
  std::unique_ptr<QRhiTextureRenderTarget> m_target;
};

#ifdef Q_OS_MACOS
int runNative(QQuickWindow &window, QQuickItem *view, Pilot &pilot,
              const QJsonObject &trace, const QString &output, QSize size,
              QSize viewSize, int pixelRatio) {
  const auto frames = trace.value("frames").toArray();
  const auto first = trace.value("first").toObject().value("review").toObject();
  const int interval = trace.value("step_millis").toInt();
  if (interval <= 0 || frames.size() >= (INT_MAX - 5000) / interval ||
      !trace.value("review_cockpit").toBool() ||
      first.value("tick").toInt(-1) != 0 ||
      first.value("end").toInt() != frames.size())
    throw std::runtime_error("Native mode requires a complete sequential city trace");
  for (qsizetype i = 0; i < frames.size(); ++i) {
    if (frames.at(i).toObject().value("review").toObject().value("tick").toInt(-1) != i + 1)
      throw std::runtime_error("Native replay trace has an unexpected tick");
  }

  window.setTitle(QStringLiteral("Pilot · Qt Quick 3D replay"));
  window.create();
  auto observer = std::make_shared<NativePresentationObserver>(
      reinterpret_cast<void *>(window.winId()));
  auto *app = QCoreApplication::instance();
  QTimer cadence;
  cadence.setTimerType(Qt::PreciseTimer);
  cadence.setInterval(interval);
  qsizetype next = 0;
  bool started = false;
  bool completed = false;
  QString error;
  QObject::connect(&window, &QQuickWindow::sceneGraphInitialized, &cadence, [&window, observer] {
    if (auto *rhi = window.rhi(); rhi && rhi->backend() == QRhi::Metal)
      observer->setAdapterName(rhi->driverInfo().deviceName.toStdString());
  }, Qt::DirectConnection);
  QObject::connect(&window, &QQuickWindow::beforeFrameBegin, &cadence, [observer] {
    observer->beginFrame();
  }, Qt::DirectConnection);
  QObject::connect(&window, &QQuickWindow::beforeSynchronizing, &cadence, [observer] {
    observer->synchronizeFrame();
  }, Qt::DirectConnection);
  QObject::connect(&window, &QQuickWindow::afterFrameEnd, &cadence, [observer] {
    observer->endFrame();
  }, Qt::DirectConnection);
  // Begin on the GUI thread once Qt has queued its first frame. Only the
  // drawable callbacks below contribute displayed-frame measurements.
  QObject::connect(&window, &QQuickWindow::frameSwapped, &cadence, [&] {
    if (!started) {
      started = true;
      cadence.start();
    }
  }, Qt::QueuedConnection);
  QObject::connect(&cadence, &QTimer::timeout, &cadence, [&] {
    try {
      observer->beginUpdate(static_cast<std::uint64_t>(next + 1));
      pilot.apply(frames.at(next++).toObject());
      if (next == frames.size()) {
        cadence.stop();
        QTimer::singleShot(750, &cadence, [&] {
          completed = true;
          app->quit();
        });
      }
    } catch (const std::exception &exception) {
      error = QString::fromUtf8(exception.what());
      app->exit(1);
    }
  });
  QTimer::singleShot(static_cast<int>(frames.size()) * interval + 5000, &cadence, [&] {
    error = QStringLiteral("Native replay did not finish");
    app->exit(1);
  });
  window.show();
  const int exited = app->exec();
  if (exited || !completed)
    throw std::runtime_error(error.isEmpty() ? "Native window closed during replay" : error.toStdString());
  if (window.effectiveDevicePixelRatio() != pixelRatio ||
      view->property("effectiveTextureSize").toSize() != viewSize * pixelRatio)
    throw std::runtime_error("Native window or viewport is at an unexpected device pixel ratio");
  const auto adapter = observer->adapterName();
  if (adapter.empty())
    throw std::runtime_error("Qt native replay did not initialize a Metal adapter");
  auto samples = observer->samples();
  if (samples.size() < 2)
    throw std::runtime_error("No presented drawable feedback");
  std::sort(samples.begin(), samples.end(), [](const auto &left, const auto &right) {
    return left.hostMicros < right.hostMicros;
  });
  QJsonArray presented;
  QJsonArray timedUpdates;
  for (const auto &sample : samples) {
    if (sample.width != size.width() || sample.height != size.height())
      throw std::runtime_error("Native drawable size does not match replay");
    presented.append(static_cast<qint64>(sample.hostMicros));
    if (sample.sequence != 0)
      timedUpdates.append(QJsonObject{
          {"sequence", static_cast<qint64>(sample.sequence)},
          {"started_host_micros", static_cast<qint64>(sample.startedHostMicros)},
          {"host_micros", static_cast<qint64>(sample.hostMicros)},
      });
  }
  window.hide();
  writeFile(output + "/present.json", QJsonDocument(QJsonObject{
      {"qt_version", qVersion()}, {"pixel_ratio", pixelRatio},
      {"adapter", QString::fromStdString(adapter)},
      {"size", QJsonArray{size.width(), size.height()}},
      {"step_millis", interval}, {"applied_ticks", static_cast<qint64>(next)},
      {"presented_host_micros", presented},
      {"timed_updates", timedUpdates},
  }).toJson());
  return 0;
}
#endif

int run(const QStringList &arguments, const QElapsedTimer &entry) {
  const auto options = arguments.mid(4);
  const bool diagnose = options.contains("--diagnose");
  const bool instanceVehicles = options.contains("--instance-vehicles");
  const bool native = options.contains("--native");
  if (arguments.size() < 4 || (native && diagnose) ||
      options.size() != int(diagnose) + int(instanceVehicles) + int(native))
    throw std::runtime_error("Usage: pilot_qt_benchmark Pilot.qml trace.json "
                             "output [--diagnose | --native] [--instance-vehicles]");
  const auto readStart = millis(entry);
  const auto trace =
      QJsonDocument::fromJson(readFile(arguments.at(2))).object();
  const auto replayRead = millis(entry) - readStart;
  const auto dimensions = trace.value("size").toArray();
  const QSize size(dimensions.at(0).toInt(), dimensions.at(1).toInt());
  const int pixelRatio = trace.contains("pixel_ratio")
                             ? trace.value("pixel_ratio").toInt()
                             : 1;
  const auto frames = trace.value("frames").toArray();
  const auto output = arguments.at(3);
  if (size.isEmpty() || frames.isEmpty() || pixelRatio < 1 ||
      size.width() % pixelRatio || size.height() % pixelRatio ||
      trace.value("samples").toInt() != 4 || !QDir().mkpath(output))
    throw std::runtime_error("Invalid replay trace or output directory");

  QElapsedTimer elapsed;
  elapsed.start();
  const QSize logicalSize(size.width() / pixelRatio, size.height() / pixelRatio);
  std::unique_ptr<Offscreen> render;
  std::unique_ptr<QQuickWindow> window;
  if (native) {
#ifdef Q_OS_MACOS
    window = std::make_unique<QQuickWindow>();
    window->setSurfaceType(QSurface::MetalSurface);
    window->resize(logicalSize);
    window->setMinimumSize(logicalSize);
    window->setMaximumSize(logicalSize);
#else
    throw std::runtime_error("Native replay requires macOS Metal");
#endif
  } else {
    render = std::make_unique<Offscreen>(logicalSize, size, pixelRatio, diagnose);
  }
  QQmlEngine engine;
  QQmlComponent component(
      &engine,
      QUrl::fromLocalFile(QFileInfo(arguments.at(1)).absoluteFilePath()));
  const bool scenario = trace.value("scenario").toInt() != 0;
  if (scenario && trace.value("schema_version").toInt() != 2)
    throw std::runtime_error("Unsupported scenario replay schema");
  if (instanceVehicles && !scenario)
    throw std::runtime_error("Explicit instancing requires a scenario replay");
  const int views = trace.value("views").toInt(1);
  if (views != 1 && views != 2)
    throw std::runtime_error("Invalid number of replay viewports");
  const auto first = trace.value("first").toObject();
  QVariantMap properties;
  if (scenario) {
    properties.insert("objects",
                      first.value("objects").toArray().toVariantList());
    properties.insert("splitView", views == 2);
    properties.insert("instanceVehicles", instanceVehicles);
    properties.insert("reviewCockpit", trace.value("review_cockpit").toBool());
    properties.insert("parkingCockpit", trace.value("parking_cockpit").toBool());
    properties.insert("reviewEvents", trace.value("review_events").toArray().toVariantList());
  }
  std::unique_ptr<QObject> root(
      component.createWithInitialProperties(properties));
  auto *item = qobject_cast<QQuickItem *>(root.get());
  if (!item)
    throw std::runtime_error(component.errorString().toStdString());
  item->setParentItem(window ? window->contentItem() : render->content());
  item->setSize(logicalSize);
  auto *view = scenario
                   ? qobject_cast<QQuickItem *>(objectProperty(item, "primary"))
                   : item;
  if (!view)
    throw std::runtime_error("Invalid primary viewport");
  QList<QObject *> stats;
  if (diagnose) {
    stats.append(objectProperty(view, "renderStats"));
    if (views == 2) {
      stats.append(
          objectProperty(objectProperty(item, "secondary"), "renderStats"));
    }
    for (auto *stat : stats)
      stat->setProperty("extendedDataCollectionEnabled", true);
  }
  const bool fullCockpit = trace.value("review_cockpit").toBool() ||
                           trace.value("parking_cockpit").toBool();
  const QSize viewportSize = fullCockpit ? QSize(1174, 550) : logicalSize;
  Pilot pilot(item, view, trace, viewportSize, instanceVehicles);
  pilot.apply(trace.value("first").toObject());
#ifdef Q_OS_MACOS
  if (window)
    return runNative(*window, view, pilot, trace, output, size, viewportSize, pixelRatio);
#endif
  const auto setup = millis(elapsed);

  elapsed.restart();
  render->draw();
  const auto cold = millis(elapsed);
  const auto entryToFirstFrame = millis(entry);
  const auto matchesViewportExtent = [&](const QObject *viewport) {
    const auto rendered = viewport->property("effectiveTextureSize").toSize();
    return rendered.width() == qint64(viewportSize.width() / views) * pixelRatio &&
           rendered.height() == qint64(viewportSize.height()) * pixelRatio;
  };
  if (!matchesViewportExtent(view) ||
      (views == 2 && !matchesViewportExtent(objectProperty(item, "secondary"))))
    throw std::runtime_error("Unexpected Qt viewport texture size");
  render->snapshot(output + "/initial.rgba");
  for (int i = 0; i < 12; ++i)
    render->draw();
  const bool warmReplay = trace.value("warm_replay").toBool();
  if (warmReplay) {
    for (qsizetype index = 0; index < frames.size(); ++index) {
      pilot.apply(frames.at(index).toObject());
      render->draw();
      if (index == frames.size() / 2)
        render->snapshot(output + "/midpoint.rgba");
    }
    pilot.apply(trace.value("first").toObject());
    render->draw();
  }

  QJsonArray prepareTimes, renderTimes, recordTimes, gpuTimes;
  for (qsizetype index = 0; index < frames.size(); ++index) {
    elapsed.restart();
    pilot.apply(frames.at(index).toObject());
    prepareTimes.append(millis(elapsed));
    elapsed.restart();
    render->draw();
    renderTimes.append(millis(elapsed));
    if (diagnose) {
      recordTimes.append(render->recordMillis());
      gpuTimes.append(render->gpuMillis());
    }
    if (!warmReplay && index == frames.size() / 2)
      render->snapshot(output + "/midpoint.rgba");
  }

  QJsonObject results = {
      {"qt_version", qVersion()},
      {"backend", "Metal"},
      {"adapter", render->rhi()->driverInfo().deviceName.constData()},
      {"size", dimensions},
      {"logical_size", QJsonArray{logicalSize.width(), logicalSize.height()}},
      {"pixel_ratio", pixelRatio},
      {"views", views},
      {"vehicle_instancing", instanceVehicles},
      {"dense_vehicles", trace.value("dense_vehicles")},
      {"setup_ms", setup},
      {"cold_ms", cold},
      {"entry_to_first_frame_ms", entryToFirstFrame},
      {"replay_read_ms", replayRead},
      {"prepare_ms", prepareTimes},
      {"render_ms", renderTimes},
      {"record_ms", recordTimes},
      {"gpu_ms", gpuTimes},
  };
  if (!stats.isEmpty()) {
    for (const char *key : {"drawCallCount", "drawVertexCount",
                            "renderPassCount", "pipelineCount"}) {
      int sum = 0;
      for (auto *stat : stats)
        sum += stat->property(key).toInt();
      results.insert(QString::fromLatin1(key), sum);
    }
  }
  writeFile(output + "/qt.json", QJsonDocument(results).toJson());
  return 0;
}

} // namespace

int main(int argc, char *argv[]) {
  QElapsedTimer entry;
  entry.start();
  QGuiApplication app(argc, argv);
  QQuickWindow::setGraphicsApi(QSGRendererInterface::Metal);
  try {
    return run(app.arguments(), entry);
  } catch (const std::exception &error) {
    qCritical("%s", error.what());
    return 1;
  }
}
