package app.weiwan.player

internal object Native {
    init {
        System.loadLibrary("weiwan_android")
    }

    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    var onCatalogChanged: (() -> Unit)? = null

    // Rust publishes catalog changes on the database thread, including while the UI is absent.
    fun catalogChanged() {
        main.post { onCatalogChanged?.invoke() }
    }

    private val codecs by lazy {
        android.media.MediaCodecList(android.media.MediaCodecList.REGULAR_CODECS)
    }

    private fun hasDecoder(mime: String) =
        codecs.codecInfos.any {
            !it.isEncoder && it.supportedTypes.any { type -> type.equals(mime, true) }
        }

    val platformFlac by lazy { !hasDecoder("audio/flac") }

    // Media3 supplies extractors and uses the device's audio renderers.
    fun decoder(path: String, container: String): String {
        val mime =
            when (container) {
                "MP3" -> "audio/mpeg"
                "FLAC" -> "audio/flac"
                "Vorbis" -> "audio/vorbis"
                "Opus" -> "audio/opus"
                "WAV" -> "audio/raw"
                else -> "audio/mp4a-latm"
            }
        if (container == "M4A" || container == "AAC") {
            val extractor = android.media.MediaExtractor()
            try {
                extractor.setDataSource(path)
                for (i in 0 until extractor.trackCount) {
                    val format = extractor.getTrackFormat(i)
                    val type = format.getString(android.media.MediaFormat.KEY_MIME) ?: continue
                    if (type.startsWith("audio/"))
                        return if (codecs.findDecoderForFormat(format) == null) ""
                        else
                            when (type) {
                                "audio/mp4a-latm" -> "AAC"
                                "audio/alac" -> "ALAC"
                                else -> type.substringAfter('/')
                            }
                }
                return ""
            } catch (_: java.io.IOException) {
                return ""
            } catch (_: RuntimeException) {
                return ""
            } finally {
                extractor.release()
            }
        }
        return if (
            mime == "audio/raw" ||
                hasDecoder(mime) ||
                (container == "FLAC" && PlatformFlacSource.supports(path))
        )
            container
        else ""
    }

    external fun initialize(data: String, storage: String): String?

    external fun state(permitted: Boolean, dark: Boolean, scale: Float, reduceMotion: Boolean)

    external fun visible(visible: Boolean)

    external fun back()

    external fun window(version: Long, center: Int): String?

    external fun artwork(version: Long, index: Int): String?

    external fun playback(
        version: Long,
        index: Int,
        ms: Long,
        duration: Long,
        playing: Boolean,
        buffering: Boolean,
        ended: Boolean,
        finishedPrevious: Boolean,
        discontinuity: Boolean,
    )

    external fun step(version: Long, direction: Int, automatic: Boolean, ms: Long): Int

    external fun problem(version: Long, index: Int, reason: String)

    external fun save()

    external fun document(action: String, local: String)

    external fun note(message: String)
}
