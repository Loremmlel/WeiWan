package app.weiwan.player

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private lateinit var player: ExoPlayer
    private lateinit var session: MediaSession
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private var request = 0
    private var closed = false
    private var requestedAt = 0L
    private var mirror: Mirror? = null

    override fun onCreate() {
        super.onCreate()
        player = ExoPlayer.Builder(this).setWakeMode(C.WAKE_MODE_LOCAL).build().apply {
            setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
            setHandleAudioBecomingNoisy(true)
            shuffleModeEnabled = false
            addListener(object : Player.Listener {
                override fun onEvents(player: Player, events: Player.Events) {
                    if (closed) return
                    val item = player.currentMediaItem ?: return
                    val version = item.mediaId.substringBefore(':').toLong()
                    val index = item.mediaId.substringAfter(':').toInt()
                    Native.playback(version, index, player.isPlaying, player.playerError != null)
                    if (BuildConfig.M0_PROBE && events.contains(Player.EVENT_IS_PLAYING_CHANGED)) {
                        Log.i("WeiwanM0", "index=$index playing=${player.isPlaying} queue=${player.mediaItemCount}")
                        if (player.isPlaying && requestedAt != 0L) {
                            Log.i("WeiwanM0", "firstAudioReadyMs=${SystemClock.elapsedRealtime() - requestedAt}")
                            requestedAt = 0
                        }
                    }
                    if (events.contains(Player.EVENT_MEDIA_ITEM_TRANSITION)) {
                        worker.execute { Native.loadSidecars(version, index, BuildConfig.M0_PROBE) }
                        updateWindow(item.mediaId, index)
                    }
                }
            })
        }
        val reopen = PendingIntent.getActivity(this, 0, Intent(this, PlayerActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        session = MediaSession.Builder(this, player).setSessionActivity(reopen).setCallback(Commands()).build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    private class Mirror(data: JSONObject) {
        val version = data.getLong("version")
        val total = data.getInt("total")
        val start = data.getInt("start")
        val items: List<MediaItem> = data.getJSONArray("songs").let { songs ->
            List(songs.length()) { i ->
                val song = songs.getJSONObject(i)
                val metadata = MediaMetadata.Builder().setTitle(song.getString("title")).setArtist(song.getString("artist"))
                if (!song.isNull("cover")) metadata.setArtworkUri(Uri.fromFile(File(song.getString("cover"))))
                MediaItem.Builder().setMediaId("$version:${start + i}").setUri(Uri.fromFile(File(song.getString("path"))))
                    .setMediaMetadata(metadata.build()).build()
            }
        }
        val end get() = start + items.size
    }

    // Keep the active MediaItem in place while bringing the surrounding logical indices into the session.
    private fun updateWindow(mediaId: String, index: Int) {
        if (closed || player.currentMediaItem?.mediaId != mediaId) return
        val old = mirror ?: return
        if ((old.start == 0 || index - old.start >= 8) && (old.end == old.total || old.end - index > 8)) return
        worker.execute {
            val next = Native.window(old.version, index)?.let { Mirror(JSONObject(it)) } ?: return@execute
            main.post {
                if (closed || mirror !== old || player.currentMediaItem?.mediaId != mediaId) return@post
                val shift = windowShift(old.start, next.start, old.items.size) ?: return@post
                mirror = next
                player.removeMediaItems(shift.remove.first, shift.remove.last + 1)
                player.addMediaItems(shift.insertAt, next.items.subList(shift.add.first, shift.add.last + 1))
                if (BuildConfig.M0_PROBE) Log.i("WeiwanM0", "window=[${next.start},${next.end}) current=$index")
            }
        }
    }

    private inner class Commands : MediaSession.Callback {
        override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
            val base = super.onConnect(session, controller)
            val commands = base.availableSessionCommands.buildUpon()
            if (controller.packageName == packageName && controller.uid == applicationInfo.uid) commands.add(selectLibrary)
            val playback = base.availablePlayerCommands.buildUpon()
                .remove(Player.COMMAND_SET_MEDIA_ITEM).remove(Player.COMMAND_CHANGE_MEDIA_ITEMS).build()
            return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(commands.build()).setAvailablePlayerCommands(playback).build()
        }

        override fun onCustomCommand(session: MediaSession, controller: MediaSession.ControllerInfo,
            command: SessionCommand, args: Bundle): ListenableFuture<SessionResult> {
            if (command != selectLibrary || controller.uid != applicationInfo.uid)
                return Futures.immediateFuture(SessionResult(SessionResult.RESULT_ERROR_PERMISSION_DENIED))
            val generation = ++request
            val index = args.getInt("index", -1)
            val libraryVersion = args.getLong("libraryVersion", -1)
            val future = SettableFuture.create<SessionResult>()
            val start = SystemClock.elapsedRealtime()
            worker.execute {
                val result = runCatching {
                    Native.mirror(if (BuildConfig.M0_PROBE) args.getInt("stressSize") else 0,
                        index, BuildConfig.M0_PROBE && args.getBoolean("full"), libraryVersion)?.let { Mirror(JSONObject(it)) }
                }
                main.post {
                    val next = result.getOrNull()
                    val code = when {
                        closed || generation != request -> SessionResult.RESULT_INFO_SKIPPED
                        next == null || index !in next.start until next.end -> SessionResult.RESULT_ERROR_BAD_VALUE
                        !Native.activate(libraryVersion, next.version, next.total) -> SessionResult.RESULT_INFO_SKIPPED
                        else -> {
                            requestedAt = start
                            mirror = next
                            player.setMediaItems(next.items, index - next.start, 0)
                            player.prepare()
                            player.play()
                            if (BuildConfig.M0_PROBE) Log.i("WeiwanM0", "total=${next.total} mirrorItems=${next.items.size} submitMs=${SystemClock.elapsedRealtime() - start}")
                            SessionResult.RESULT_SUCCESS
                        }
                    }
                    future.set(SessionResult(code))
                }
            }
            return future
        }
    }

    override fun onDestroy() {
        closed = true
        session.release()
        player.release()
        worker.shutdown()
        super.onDestroy()
    }

    companion object {
        val selectLibrary = SessionCommand("app.weiwan.player.SELECT_LIBRARY", Bundle.EMPTY)
    }
}
