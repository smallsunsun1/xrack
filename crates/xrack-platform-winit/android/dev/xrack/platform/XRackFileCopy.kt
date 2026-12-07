package dev.xrack.platform

import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

internal fun copyWithinBudget(input: InputStream, output: OutputStream, maxBytes: Long, tooLarge: String): Long {
    var remaining = maxBytes
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (true) {
        val length = input.read(buffer, 0, remaining.coerceAtMost(buffer.size.toLong() - 1).toInt() + 1)
        if (length < 0) return maxBytes - remaining
        if (length > remaining) throw IOException(tooLarge)
        output.write(buffer, 0, length)
        remaining -= length
    }
}
