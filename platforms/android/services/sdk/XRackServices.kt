package dev.xrack.platform

/** Stateless JNI calls. No native handles need to outlive the SDK objects. */
internal object XRackServices {
    init { System.loadLibrary("xrack_mobile_runtime") }
    @JvmStatic external fun validDelivery(id: String, route: String): Boolean
    @JvmStatic external fun delivery(state: ByteArray?, id: String?, route: String?): ByteArray?
    @JvmStatic external fun jitter(words: LongArray, prefill: Int, sequence: Long): Int
    @JvmStatic external fun profileCsv(history: LongArray, written: Long): String
    @JvmStatic external fun profileSummary(history: LongArray, written: Long, budgetMs: Double): DoubleArray
}
