package app.weiwan.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WindowShiftTest {
    @Test fun movingInEitherDirectionPreservesTheOverlappingItems() {
        val size = 65
        for (delta in (1 - size) until size) {
            val old = (100 until 100 + size).toMutableList()
            val next = (100 + delta until 100 + delta + size).toList()
            val shift = windowShift(100, 100 + delta, size)
            if (delta == 0) { assertNull(shift); continue }
            checkNotNull(shift)
            val overlap = old.intersect(next.toSet())
            old.subList(shift.remove.first, shift.remove.last + 1).clear()
            assertEquals(overlap.toList(), old)
            old.addAll(shift.insertAt, next.slice(shift.add))
            assertEquals(next, old)
        }
    }
}
