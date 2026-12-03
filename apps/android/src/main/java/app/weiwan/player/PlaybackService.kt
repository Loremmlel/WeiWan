package app.weiwan.player

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import java.io.File
import java.util.concurrent.Executors
import org.json.JSONObject

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private lateinit var player: ExoPlayer
    private lateinit var session: MediaSession
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private var request = 0
    private var refreshing = false
    private var catalogDirty = false
    private var closed = false
    private var mirror: Mirror? = null
    private var failures = 0
    private var finishedPrevious = false
    private var recovering = false
    private val tick =
        object : Runnable {
            override fun run() {
                if (!closed && player.isPlaying) {
                    publish()
                    main.postDelayed(this, sampleInterval())
                }
            }
        }

    override fun onCreate() {
        super.onCreate()
        val app = application as PlayerApplication
        val sources =
            ResolvingDataSource.Factory(DefaultDataSource.Factory(this) { PlatformFlacSource() }) {
                data ->
                if (!app.storageGranted()) {
                    app.syncConfiguration(false)
                    throw androidx.media3.datasource.DataSourceException(
                        PlaybackException.ERROR_CODE_IO_NO_PERMISSION
                    )
                }
                if (data.uri.scheme == "weiwan-unavailable")
                    throw java.io.FileNotFoundException("曲目不可用")
                data
            }
        player =
            ExoPlayer.Builder(this)
                .setWakeMode(C.WAKE_MODE_LOCAL)
                .setMediaSourceFactory(DefaultMediaSourceFactory(sources))
                .build()
        player.setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                .build(),
            true,
        )
        player.setHandleAudioBecomingNoisy(true)
        player.addListener(
            object : Player.Listener {
                override fun onMediaItemTransition(item: MediaItem?, reason: Int) {
                    finishedPrevious =
                        reason == Player.MEDIA_ITEM_TRANSITION_REASON_AUTO ||
                            reason == Player.MEDIA_ITEM_TRANSITION_REASON_REPEAT
                }

                override fun onPlayerError(error: PlaybackException) {
                    val m = mirror ?: return
                    val index = currentIndex()
                    if (index < 0) return
                    val reason =
                        when (error.errorCode) {
                            PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND -> "找不到文件"
                            PlaybackException.ERROR_CODE_IO_NO_PERMISSION -> "没有文件访问权限"
                            PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED -> "不支持这种格式"
                            else -> "无法解码或读取文件"
                        }
                    val retry =
                        error.errorCode != PlaybackException.ERROR_CODE_IO_NO_PERMISSION &&
                            player.playWhenReady &&
                            ++failures < 5
                    Native.problem(m.version, index, if (failures >= 5) "连续五首无法播放，已暂停" else reason)
                    if (!retry || !step(1)) {
                        player.pause()
                        Native.save()
                    }
                }

                override fun onEvents(player: Player, events: Player.Events) {
                    if (closed || recovering) return
                    if (player.isPlaying) failures = 0
                    publish(events.contains(Player.EVENT_POSITION_DISCONTINUITY))
                    if (events.contains(Player.EVENT_IS_PLAYING_CHANGED)) {
                        main.removeCallbacks(tick)
                        if (player.isPlaying) main.postDelayed(tick, sampleInterval())
                    }
                    if (events.contains(Player.EVENT_MEDIA_ITEM_TRANSITION)) {
                        updateWindow()
                        updateArtwork()
                    }
                    if (player.playbackState == Player.STATE_ENDED && player.playWhenReady) {
                        val m = mirror ?: return
                        if (m.repeat != 1 || !step(1, automatic = true)) player.pause()
                    }
                }
            }
        )
        val controls =
            object : ForwardingPlayer(player) {
                override fun getAvailableCommands(): Player.Commands {
                    val commands = super.getAvailableCommands().buildUpon()
                    val m = mirror
                    if (m != null && (currentIndex() < m.total - 1 || m.repeat == 1)) {
                        commands
                            .add(Player.COMMAND_SEEK_TO_NEXT)
                            .add(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM)
                    }
                    if (m != null && (currentIndex() > 0 || m.repeat == 1)) {
                        commands
                            .add(Player.COMMAND_SEEK_TO_PREVIOUS)
                            .add(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
                    }
                    return commands.build()
                }

                override fun isCommandAvailable(command: Int) = availableCommands.contains(command)

                override fun play() {
                    failures = 0
                    super.play()
                }

                override fun seekToNext() {
                    manualStep(1)
                }

                override fun seekToNextMediaItem() {
                    manualStep(1)
                }

                override fun seekToPrevious() {
                    manualStep(-1)
                }

                override fun seekToPreviousMediaItem() {
                    manualStep(-1)
                }
            }
        val reopen =
            PendingIntent.getActivity(
                this,
                0,
                Intent(this, PlayerActivity::class.java),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        session =
            MediaSession.Builder(this, controls)
                .setSessionActivity(reopen)
                .setCallback(Commands())
                .build()
        Native.onCatalogChanged = {
            catalogDirty = true
            refreshCatalogIfReady()
        }
    }

    private fun currentIndex(): Int {
        val m = mirror ?: return -1
        val local = player.currentMediaItemIndex
        val item = m.items.getOrNull(local) ?: return -1
        if (item.mediaId != player.currentMediaItem?.mediaId) return -1
        return m.start + local
    }

    private fun sampleInterval() = if (PlayerActivity.visibleActivity == null) 10_000L else 250L

    private fun publish(discontinuity: Boolean = false) {
        val m = mirror ?: return
        if (recovering) return
        val index = currentIndex()
        if (index < 0) return
        Native.playback(
            m.version,
            index,
            player.currentPosition.coerceAtLeast(0),
            player.duration.coerceAtLeast(0),
            player.isPlaying,
            player.playbackState == Player.STATE_BUFFERING,
            player.playbackState == Player.STATE_ENDED,
            finishedPrevious,
            discontinuity,
        )
        finishedPrevious = false
    }

    private fun manualStep(direction: Int) {
        failures = 0
        step(direction)
    }

    private fun step(dir: Int, automatic: Boolean = false): Boolean {
        val m = mirror ?: return false
        val position = if (recovering) 0L else player.currentPosition
        val target = Native.step(m.version, dir, automatic, position)
        if (target < 0) return false
        if (!recovering && target in m.start until m.end) {
            player.seekTo(target - m.start, 0)
            if (player.playbackState == Player.STATE_IDLE) player.prepare()
        } else {
            recovering = true
            refresh(if (player.playWhenReady) "sync" else "paused", m.version)
        }
        return true
    }

    private class Mirror(data: JSONObject) {
        val version = data.getLong("version")
        val index = data.getInt("index")
        val total = data.getInt("total")
        val start = data.getInt("start")
        val position = data.getLong("position")
        val repeat = data.getInt("repeat")
        val items: List<MediaItem> =
            data.getJSONArray("songs").let { songs ->
                List(songs.length()) { i ->
                    val s = songs.getJSONObject(i)
                    val md =
                        MediaMetadata.Builder()
                            .setTitle(s.getString("title"))
                            .setArtist(s.getString("artist"))
                            .setAlbumTitle(s.getString("album"))
                    if (!s.isNull("cover"))
                        md.setArtworkUri(Uri.fromFile(File(s.getString("cover"))))
                    MediaItem.Builder()
                        .setMediaId(s.getString("id"))
                        .setUri(
                            if (s.getBoolean("unavailable"))
                                Uri.fromParts("weiwan-unavailable", s.getString("id"), null)
                            else if (s.optString("codec") == "FLAC" && Native.platformFlac)
                                Uri.Builder()
                                    .scheme(PlatformFlacSource.SCHEME)
                                    .path(s.getString("path"))
                                    .build()
                            else Uri.fromFile(File(s.getString("path")))
                        )
                        .setMediaMetadata(md.build())
                        .build()
                }
            }
        val end
            get() = start + items.size
    }

    private fun refreshCatalogIfReady() {
        if (catalogDirty && !refreshing && !closed && mirror != null) {
            refresh("catalog", -1)
        }
    }

    private fun refresh(mode: String, expected: Long, done: (Int) -> Unit = {}) {
        if (mode == "restore" && (mirror != null || refreshing)) {
            publish()
            done(SessionResult.RESULT_SUCCESS)
            return
        }
        val serial = ++request
        refreshing = true
        catalogDirty = false
        worker.execute {
            val next = Native.window(expected, -1)?.let { Mirror(JSONObject(it)) }
            main.post {
                if (serial == request) refreshing = false
                if (closed || serial != request || next == null) {
                    if (serial == request) recovering = false
                    done(SessionResult.RESULT_INFO_SKIPPED)
                    refreshCatalogIfReady()
                    return@post
                }
                val local = next.index - next.start
                val selected = next.items[local]
                val current = player.currentMediaItem
                if (mode == "catalog" && mirror?.version == next.version &&
                    current != null && current.mediaId != selected.mediaId) {
                    // A transition won the race with the background read. Refresh its window.
                    publish()
                    catalogDirty = true
                    refreshCatalogIfReady()
                    done(SessionResult.RESULT_INFO_SKIPPED)
                    return@post
                }
                val retainPlayback = mode == "keep" || mode == "catalog"
                val keep =
                    retainPlayback &&
                        selected.mediaId == current?.mediaId &&
                        selected.localConfiguration?.uri == current.localConfiguration?.uri
                val play = mode == "sync" || (retainPlayback && player.playWhenReady)
                recovering = true
                mirror = next
                player.repeatMode =
                    when {
                        next.repeat == 2 -> Player.REPEAT_MODE_ONE
                        next.repeat == 1 && next.total == next.items.size -> Player.REPEAT_MODE_ALL
                        else -> Player.REPEAT_MODE_OFF
                    }
                if (keep) {
                    // Keep the current source and decoder while editing the surrounding queue.
                    val old = player.currentMediaItemIndex
                    player.removeMediaItems(old + 1, player.mediaItemCount)
                    player.removeMediaItems(0, old)
                    player.replaceMediaItem(0, selected)
                    player.addMediaItems(0, next.items.subList(0, local))
                    player.addMediaItems(next.items.subList(local + 1, next.items.size))
                } else {
                    val prepare = play || selected.localConfiguration?.uri?.scheme != "weiwan-unavailable"
                    player.playWhenReady = false
                    if (!prepare) player.stop()
                    player.setMediaItems(next.items, local, next.position.coerceAtLeast(0))
                    if (prepare) player.prepare()
                    player.playWhenReady = play
                }
                recovering = false
                publish()
                updateArtwork()
                main.removeCallbacks(tick)
                if (player.isPlaying) main.postDelayed(tick, sampleInterval())
                done(SessionResult.RESULT_SUCCESS)
                refreshCatalogIfReady()
            }
        }
    }

    private fun updateArtwork() {
        val m = mirror ?: return
        val serial = request
        val id = player.currentMediaItem?.mediaId ?: return
        val index = currentIndex()
        worker.execute {
            val art = Native.artwork(m.version, index) ?: return@execute
            main.post {
                if (
                    closed || request != serial || mirror?.version != m.version || player.currentMediaItem?.mediaId != id
                )
                    return@post
                val item = player.currentMediaItem ?: return@post
                val uri = Uri.fromFile(File(art))
                if (item.mediaMetadata.artworkUri != uri)
                    player.replaceMediaItem(
                        player.currentMediaItemIndex,
                        item
                            .buildUpon()
                            .setMediaMetadata(
                                item.mediaMetadata.buildUpon().setArtworkUri(uri).build()
                            )
                            .build(),
                    )
            }
        }
    }

    private fun updateWindow() {
        val old = mirror ?: return
        val index = currentIndex()
        if (
            index < 0 ||
                (old.start == 0 || index - old.start >= 8) &&
                    (old.end == old.total || old.end - index > 8)
        )
            return
        worker.execute {
            val next =
                Native.window(old.version, index)?.let { Mirror(JSONObject(it)) } ?: return@execute
            main.post {
                if (closed || mirror !== old || currentIndex() != index) return@post
                val shift = windowShift(old.start, next.start, old.items.size) ?: return@post
                mirror = next
                player.removeMediaItems(shift.remove.first, shift.remove.last + 1)
                player.addMediaItems(
                    shift.insertAt,
                    next.items.subList(shift.add.first, shift.add.last + 1),
                )
            }
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    private inner class Commands : MediaSession.Callback {
        override fun onConnect(
            session: MediaSession,
            controller: MediaSession.ControllerInfo,
        ): MediaSession.ConnectionResult {
            val base = super.onConnect(session, controller)
            val commands = base.availableSessionCommands.buildUpon()
            if (controller.uid == applicationInfo.uid && controller.packageName == packageName)
                commands.add(sync)
            val playback =
                base.availablePlayerCommands
                    .buildUpon()
                    .remove(Player.COMMAND_SET_MEDIA_ITEM)
                    .remove(Player.COMMAND_CHANGE_MEDIA_ITEMS)
                    .build()
            return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(commands.build())
                .setAvailablePlayerCommands(playback)
                .build()
        }

        override fun onCustomCommand(
            session: MediaSession,
            controller: MediaSession.ControllerInfo,
            command: SessionCommand,
            args: Bundle,
        ): ListenableFuture<SessionResult> {
            if (command != sync || controller.uid != applicationInfo.uid)
                return Futures.immediateFuture(
                    SessionResult(SessionResult.RESULT_ERROR_PERMISSION_DENIED)
                )
            val result = SettableFuture.create<SessionResult>()
            val mode = args.getString("mode", "restore")
            if (mode == "sample") {
                publish()
                main.removeCallbacks(tick)
                if (player.isPlaying) main.postDelayed(tick, sampleInterval())
                return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
            }
            if (mode == "sync") failures = 0
            refresh(mode, args.getLong("version", -1)) { result.set(SessionResult(it)) }
            return result
        }
    }

    override fun onDestroy() {
        Native.onCatalogChanged = null
        closed = true
        main.removeCallbacks(tick)
        publish()
        if ((application as PlayerApplication).libraryError == null) Native.save()
        session.release()
        player.release()
        worker.shutdown()
        super.onDestroy()
    }

    companion object {
        val sync = SessionCommand("app.weiwan.player.SYNC_QUEUE", Bundle.EMPTY)
    }
}
