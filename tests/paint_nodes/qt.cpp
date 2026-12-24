#include "../../examples/charts/benchmark/qt_target.h"
#include <QSGSimpleRectNode>
#include <QQuickImageProvider>

class SensorImage final : public QQuickImageProvider {
public:
    SensorImage() : QQuickImageProvider(QQuickImageProvider::Image) {}
    QImage requestImage(const QString &, QSize *size, const QSize &) override {
        QImage image(16, 16, QImage::Format_RGBA8888);
        for (int y = 0; y < 16; ++y) {
            for (int x = 0; x < 16; ++x)
                image.setPixelColor(x, y, (x < 8) != (y < 8) ?
                    QColor(24, 192, 170) : QColor(235, 117, 74));
        }
        if (size) *size = image.size();
        return image;
    }
};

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
    const QStringList scenarios = {"sparse", "clip", "list", "text", "subtree", "mixed", "mixed-edit", "mixed-glyph", "mixed-many", "mixed-ltr", "mixed-bidi"};
    if (args.size() != 3 || !scenarios.contains(args[1])) {
        std::cerr << "usage: native_items sparse|clip|list|text|subtree|mixed|mixed-edit|mixed-glyph|mixed-many|mixed-ltr|mixed-bidi output.rgba\n";
        return 1;
    }
    QQuickWindow::setGraphicsApi(QSGRendererInterface::Metal);
    Target target;
    const auto scenario = args[1];
    const bool clips = scenario == "clip";
    std::vector<Badge *> badges;
    QQmlEngine engine;
    std::unique_ptr<QObject> list;
    const bool mixed = scenario.startsWith("mixed");
    const bool translated = scenario == "mixed-ltr" || scenario == "mixed-bidi";
    const QStringList words = scenario == "mixed-bidi" ?
        QStringList{"حرارة","מהירות","A לחץ","جهد V","أداء","מצב","سرعة","קו B"} :
        QStringList{"温度","東京","速率","서울","Δείγμα","Café","Датчик","München"};
    std::vector<QQuickItem *> labels;
    if (mixed) {
        engine.addImageProvider("sensor", new SensorImage);
        QQmlComponent component(&engine);
        component.setData(R"(import QtQuick
Rectangle {
    x: 12; y: 16; width: 464; height: 256; color: "#183645"
    Repeater {
        model: 24
        Item {
            required property int index
            x: 8 + (index % 3) * 152; y: 6 + Math.floor(index / 3) * 31
            width: 142; height: 24
            Image { y: 4; width: 16; height: 16; source: "image://sensor/icon" }
            Text {
                x: 24; width: 118; height: 24; color: "white"
                font.family: "Arial"; font.pixelSize: 14; horizontalAlignment: Text.AlignLeft
                text: "Sensor " + ("0" + parent.index).slice(-2)
            }
        }
    }
})", QUrl());
        list.reset(component.create());
        if (!list) throw std::runtime_error(component.errorString().toStdString());
        auto *root = qobject_cast<QQuickItem *>(list.get());
        root->setParentItem(target.content());
        target.content()->window()->setColor(QColor(16, 32, 48));
        for (auto *row : root->childItems())
            if (row->childItems().size() == 2) labels.push_back(row->childItems().last());
        if (labels.size() != 24) throw std::runtime_error("incomplete mixed scene");
    } else if (scenario == "subtree") {
        QQmlComponent component(&engine);
        component.setData(R"(import QtQuick
Rectangle {
    x: 132; y: 68; width: 224; height: 144
    color: "#183645"; rotation: 90; antialiasing: false
    Repeater {
        model: 40
        Rectangle {
            required property int index
            x: 12 + (index % 10) * 20; y: 10 + Math.floor(index / 10) * 20
            width: 14; height: 14; antialiasing: false
            color: index % 2 ? "#99dc4655" : "#18c0aa"
        }
    }
})", QUrl());
        list.reset(component.create());
        if (!list) throw std::runtime_error(component.errorString().toStdString());
        qobject_cast<QQuickItem *>(list.get())->setParentItem(target.content());
        target.content()->window()->setColor(QColor(16, 32, 48));
    } else if (scenario == "sparse" || clips) {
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
    if (translated) {
        for (int n = 0; n < 24; ++n)
            labels[n]->setProperty("text", QString("%1 %2").arg(words[n/3]).arg(n, 4, 10, QChar('0')));
    }
    if (scenario == "mixed-many") {
        for (int n = 0; n < 24; ++n)
            labels[n]->setProperty("text", QString("Sensor %1").arg(n, 4, 10, QChar('0')));
    }
    target.frame();
    for (int i = 0; i < 145; ++i) {
        QElapsedTimer clock;
        clock.start();
        if (mixed) {
            static_cast<QQuickItem *>(list.get())->setX(12 + (i + 1) % 24);
            if (translated) {
                for (int n = 0; n < 8; ++n)
                    labels[3*n + i%3]->setProperty("text", QString("%1 %2").arg(words[n]).arg(24 + 8*i + n, 4, 10, QChar('0')));
            }
            if (scenario == "mixed-many") {
                for (int n = 0; n < 8; ++n)
                    labels[3*n + i%3]->setProperty("text", QString("Sensor %1").arg(24 + 8*i + n, 4, 10, QChar('0')));
            }
            if (scenario == "mixed-glyph")
                labels.front()->setProperty("text", QString("Sensor 0%1").arg((i + 1) % 2));
            if (scenario == "mixed-edit")
                labels[i % 24]->setProperty("text", QString("Sensor %1").arg((i + 1) % 100, 2, 10, QChar('0')));
        } else if (scenario == "subtree") {
            auto *root = static_cast<QQuickItem *>(list.get());
            root->setX(132 + (i + 1) % 24);
            root->setRotation(90 * (1 + (i + 1) % 3));
            root->setScale((i + 1) % 2 ? 0.5 : 1.0);
        } else if (list) list->setProperty("contentY", 24 * (i + 1));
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
