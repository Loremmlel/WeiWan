package app.weiwan.player

import android.media.AudioFormat
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri
import androidx.media3.common.C
import androidx.media3.datasource.BaseDataSource
import androidx.media3.datasource.DataSpec
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Android 8.0's FLAC extractor can supply PCM even without a standalone FLAC MediaCodec. Expose
 * those samples as a seekable RF64 stream to Media3's regular WAV extractor.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class PlatformFlacSource : BaseDataSource(false) {
    private var extractor: MediaExtractor? = null
    private var uri: Uri? = null
    private var header = ByteBuffer.allocate(0)
    private var samples = ByteBuffer.allocate(0)
    private var remaining = 0L
    private var skip = 0L

    override fun getUri() = uri

    override fun open(dataSpec: DataSpec): Long {
        transferInitializing(dataSpec)
        val reader = MediaExtractor()
        extractor = reader
        try {
            reader.setDataSource(dataSpec.uri.path ?: throw IOException("Missing FLAC path"))
            val track =
                (0 until reader.trackCount).firstOrNull { isPcm(reader.getTrackFormat(it)) }
                    ?: throw IOException("Platform FLAC output unavailable")
            reader.selectTrack(track)
            val format = reader.getTrackFormat(track)
            val rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
            val channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
            val floating =
                format.containsKey(MediaFormat.KEY_PCM_ENCODING) &&
                    format.getInteger(MediaFormat.KEY_PCM_ENCODING) ==
                        AudioFormat.ENCODING_PCM_FLOAT
            val bytesPerSample = if (floating) 4 else 2
            val frame = channels * bytesPerSample
            val frames = (format.getLong(MediaFormat.KEY_DURATION) * rate + 500_000) / 1_000_000
            val dataSize = frames * frame
            header =
                ByteBuffer.allocate(80).order(ByteOrder.LITTLE_ENDIAN).apply {
                    put("RF64".toByteArray())
                    putInt(-1)
                    put("WAVEds64".toByteArray())
                    putInt(28)
                    putLong(72 + dataSize)
                    putLong(dataSize)
                    putLong(frames)
                    putInt(0)
                    put("fmt ".toByteArray())
                    putInt(16)
                    putShort(if (floating) 3 else 1)
                    putShort(channels.toShort())
                    putInt(rate)
                    putInt(rate * frame)
                    putShort(frame.toShort())
                    putShort((bytesPerSample * 8).toShort())
                    put("data".toByteArray())
                    putInt(-1)
                    flip()
                }
            val headerSize = header.limit()
            val total = headerSize + dataSize
            if (dataSpec.position > total) throw IOException("FLAC offset exceeds length")
            remaining = total - dataSpec.position
            if (dataSpec.length != C.LENGTH_UNSET.toLong())
                remaining = minOf(remaining, dataSpec.length)
            header.position(minOf(dataSpec.position, headerSize.toLong()).toInt())
            val offset = (dataSpec.position - headerSize).coerceAtLeast(0)
            if (offset > 0)
                reader.seekTo(
                    offset / frame * 1_000_000 / rate,
                    MediaExtractor.SEEK_TO_PREVIOUS_SYNC,
                )
            val firstFrame = (reader.sampleTime.coerceAtLeast(0) * rate + 500_000) / 1_000_000
            skip = (offset - firstFrame * frame).coerceAtLeast(0)
            // FLAC permits at most 65,535 PCM frames in a block.
            samples = ByteBuffer.allocateDirect(65_535 * frame)
            samples.limit(0)
            uri = dataSpec.uri
            transferStarted(dataSpec)
            return remaining
        } catch (error: Exception) {
            close()
            if (error is IOException) throw error
            else throw IOException("Cannot read FLAC samples", error)
        }
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (remaining == 0L) return C.RESULT_END_OF_INPUT
        val source =
            if (header.hasRemaining()) header
            else {
                val reader = extractor ?: throw IOException("FLAC source closed")
                while (!samples.hasRemaining()) {
                    samples.clear()
                    val count = reader.readSampleData(samples, 0)
                    if (count < 0) return C.RESULT_END_OF_INPUT
                    val discard = minOf(skip, count.toLong()).toInt()
                    samples.limit(count)
                    samples.position(discard)
                    skip -= discard
                    reader.advance()
                }
                samples
            }
        val count = minOf(length.toLong(), remaining, source.remaining().toLong()).toInt()
        source.get(buffer, offset, count)
        remaining -= count
        bytesTransferred(count)
        return count
    }

    override fun close() {
        extractor?.release()
        extractor = null
        if (uri != null) {
            uri = null
            transferEnded()
        }
    }

    companion object {
        const val SCHEME = "weiwan-flac"

        private fun isPcm(format: MediaFormat): Boolean {
            if (
                format.getString(MediaFormat.KEY_MIME) != "audio/raw" ||
                    !format.containsKey(MediaFormat.KEY_DURATION)
            )
                return false
            return !format.containsKey(MediaFormat.KEY_PCM_ENCODING) ||
                format.getInteger(MediaFormat.KEY_PCM_ENCODING) in
                    listOf(AudioFormat.ENCODING_PCM_16BIT, AudioFormat.ENCODING_PCM_FLOAT)
        }

        fun supports(path: String): Boolean {
            val reader = MediaExtractor()
            return try {
                reader.setDataSource(path)
                (0 until reader.trackCount).any { isPcm(reader.getTrackFormat(it)) }
            } catch (_: Exception) {
                false
            } finally {
                reader.release()
            }
        }
    }
}
