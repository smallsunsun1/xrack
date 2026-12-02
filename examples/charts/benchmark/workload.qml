import QtQuick

Canvas {
    id: drawing
    width: 512
    height: 288
    renderStrategy: Canvas.Immediate
    property bool vectors: false
    property bool firstAlternate: false
    property bool allAlternate: false
    property int paints: 0
    readonly property int commandCount: vectors ? 128 : 512

    function updateOne(alternate) {
        firstAlternate = alternate
        markDirty(Qt.rect(2, 2, 13, 13))
    }

    function rebuild(alternate) {
        allAlternate = alternate
        firstAlternate = alternate
        requestPaint()
    }

    onAvailableChanged: if (available) requestPaint()
    onPaint: (region) => {
        const ctx = getContext("2d")
        ctx.clearRect(region.x, region.y, region.width, region.height)
        for (let index = 0; index < commandCount; ++index) {
            const x = 3 + index % 32 * 16
            const y = 3 + Math.floor(index / 32) * 16
            if (x + 12 <= region.x || y + 12 <= region.y
                    || x - 1 >= region.x + region.width || y - 1 >= region.y + region.height)
                continue
            const ink = (index === 0 ? firstAlternate : allAlternate) ? "#bd4c28" : "#2873b4"
            if (vectors) {
                ctx.strokeStyle = ink
                ctx.lineWidth = 2
                ctx.beginPath()
                ctx.moveTo(x, y + 8)
                ctx.bezierCurveTo(x + 2, y, x + 7, y, x + 10, y + 8)
                ctx.stroke()
            } else {
                ctx.fillStyle = ink
                ctx.fillRect(x, y, 10, 10)
            }
        }
        ++paints
    }
}
