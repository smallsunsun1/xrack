#include "qt_target.h"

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
