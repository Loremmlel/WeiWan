package app.weiwan.player

internal data class WindowShift(val remove: IntRange, val insertAt: Int, val add: IntRange)

// old and new windows have the same size and overlap at the currently playing item.
internal fun windowShift(oldStart: Int, nextStart: Int, size: Int): WindowShift? {
    val delta = nextStart - oldStart
    if (delta == 0) return null
    require(delta in (1 - size) until size)
    return if (delta > 0) WindowShift(0 until delta, size - delta, (size - delta) until size)
        else WindowShift((size + delta) until size, 0, 0 until -delta)
}
