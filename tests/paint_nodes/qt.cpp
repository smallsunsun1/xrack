#include "../../examples/charts/benchmark/qt_target.h"
#include <QSGSimpleRectNode>

class Badge final : public QQuickItem {
public:
    Badge(QQuickItem *parent) : QQuickItem(parent) {
        setFlag(ItemHasContents);
        setSize(QSizeF(28, 28));
    }

    void toggle() {
        active = !active;
        update();
    }

    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override {
        auto *rect = static_cast<QSGSimpleRectNode *>(old);
        if (!rect) rect = new QSGSimpleRectNode;
        rect->setRect(boundingRect());
        rect->setColor(active ? QColor(220, 40, 30) : QColor(35, 120, 190));
        return rect;
    }
private:
    bool active = false;
};

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    const QStringList args = app.arguments();
    const QStringList scenarios = {"sparse", "clip", "list", "text"};
    if (args.size() != 3 || !scenarios.contains(args[1])) {
        std::cerr << "usage: native_items sparse|clip|list|text output.rgba\n";
        return 1;
    }
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Metal);
    Target target;
    const auto scenario = args[1];
    const bool clips = scenario == "clip";
    std::vector<Badge *> badges;
    QQmlEngine engine;
    std::unique_ptr<QObject> list;
    if (scenario == "sparse" || clips) {
        for (int i = 0; i < 144; ++i) {
            auto *parent = target.content();
            QPointF position(i % 16 * 32 + 2, i / 16 * 32 + 2);
            if (clips) {
                for (int depth = 0; depth < 3; ++depth) {
                    auto *item = new QQuickItem(parent);
                    item->setPosition(depth == 0 ? position : QPointF(2, 2));
                    item->setSize(QSizeF(28 - 4 * depth, 28 - 4 * depth));
                    item->setClip(true);
                    parent = item;
                }
                position = QPointF(-4, -4);
            }
            auto *badge = new Badge(parent);
            badge->setPosition(position);
            badges.push_back(badge);
        }
    } else {
        QQmlComponent component(&engine);
        QByteArray source = R"(import QtQuick
ListView {
    width: 512; height: 288; clip: true; model: 1000
    delegate: Rectangle {
        required property int index
        width: 512; height: 24
        color: index % 2 === 0 ? "#263750" : "#304565"
        LABEL
    }
})";
        source.replace("LABEL", scenario == "text" ?
          R"(Text { x: 8; y: 2; color: "white"; font.pixelSize: 14; text: "History " + parent.index })" : "");
        component.setData(source, QUrl());
        list.reset(component.create());
        if (!list) throw std::runtime_error(component.errorString().toStdString());
        qobject_cast<QQuickItem *>(list.get())->setParentItem(target.content());
    }
    std::vector<double> totals, records;
    target.frame();
    for (int i = 0; i < 145; ++i) {
        QElapsedTimer clock;
        clock.start();
        if (list) list->setProperty("contentY", 24 * (i + 1));
        else badges[i % 144]->toggle();
        const double update = clock.nsecsElapsed() / 1e6;
        double recorded = update + target.frame();
        double total = clock.nsecsElapsed() / 1e6;
        if (i >= 24) {
            totals.push_back(total);
            records.push_back(recorded);
        }
    }
    target.snapshot(args[2]);
    QJsonObject report{{"scenario",scenario},{"qt",qVersion()},{"total",stats(totals)},{"record",stats(records)}};
    std::cout << QJsonDocument(report).toJson(QJsonDocument::Compact).constData() << '\n';
}
