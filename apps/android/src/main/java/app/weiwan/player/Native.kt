package app.weiwan.player

internal object Native {
    init { System.loadLibrary("weiwan_android") }
    external fun state(permitted: Boolean, dark: Boolean, fontScale: Float): Boolean
    external fun visible(visible: Boolean)
    external fun scan(storage: String)
    external fun mirror(stressSize: Int, center: Int, full: Boolean, libraryVersion: Long): String?
    external fun activate(libraryVersion: Long, version: Long, total: Int): Boolean
    external fun window(version: Long, center: Int): String?
    external fun playback(version: Long, index: Int, playing: Boolean, error: Boolean)
    external fun loadSidecars(version: Long, index: Int, probe: Boolean)
    external fun back()
}
