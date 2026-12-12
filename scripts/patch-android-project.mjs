#!/usr/bin/env node
/**
 * Patches the Tauri-generated Android project (`src-tauri/gen/android`) after
 * `npx tauri android init --ci`:
 *  1. Adds required audio & foreground-service permissions and registers
 *     `PlaybackForegroundService` and `SyncForegroundService` in `AndroidManifest.xml`.
 *  2. Generates `PlaybackForegroundService.kt` (foreground media playback) and
 *     `SyncForegroundService.kt` (dataSync transfer that survives screen-off).
 *  3. Updates `MainActivity.kt` to request `READ_MEDIA_AUDIO` (API 33+) /
 *     `READ_EXTERNAL_STORAGE` (API <= 32) at launch and start the foreground service.
 *  4. Copies the launcher icons from `src-tauri/icons/android` into the generated
 *     project; `tauri android init` otherwise ships the template's default icons.
 *  5. Adds a release signing config driven by `ANDROID_RELEASE_*` env vars so CI
 *     can build a signed release APK instead of the debug variant.
 *  6. Disables AGP 9's strict R8 keep-rule mode, which strips the default
 *     constructors ML Kit's barcode providers rely on (mlkit#1007).
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const androidMainDir = path.join(repoRoot, 'src-tauri', 'gen', 'android', 'app', 'src', 'main');
const manifestPath = path.join(androidMainDir, 'AndroidManifest.xml');
const gradleAppPath = path.join(repoRoot, 'src-tauri', 'gen', 'android', 'app', 'build.gradle.kts');
const javaRootDir = path.join(androidMainDir, 'java');
const androidResDir = path.join(androidMainDir, 'res');
const androidIconsDir = path.join(repoRoot, 'src-tauri', 'icons', 'android');

function findMainActivity(dir) {
    if (!fs.existsSync(dir)) return null;
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            const found = findMainActivity(fullPath);
            if (found) return found;
        } else if (entry.isFile() && entry.name === 'MainActivity.kt') {
            return fullPath;
        }
    }
    return null;
}

function patchIcons() {
    if (!fs.existsSync(androidIconsDir)) {
        throw new Error(`Android icons not found at ${androidIconsDir}; run \`npm run tauri icon\` first.`);
    }
    fs.cpSync(androidIconsDir, androidResDir, { recursive: true, force: true });
    console.log(`[patch-android] Copied launcher icons into ${path.relative(repoRoot, androidResDir)}`);
}

function patchManifest() {
    if (!fs.existsSync(manifestPath)) {
        throw new Error(`AndroidManifest.xml not found at ${manifestPath}`);
    }

    let manifest = fs.readFileSync(manifestPath, 'utf8');

    const permissions = [
        {
            name: 'android.permission.INTERNET',
            tag: '    <uses-permission android:name="android.permission.INTERNET" />',
        },
        {
            name: 'android.permission.READ_MEDIA_AUDIO',
            tag: '    <uses-permission android:name="android.permission.READ_MEDIA_AUDIO" />',
        },
        {
            name: 'android.permission.READ_EXTERNAL_STORAGE',
            tag: '    <uses-permission android:name="android.permission.READ_EXTERNAL_STORAGE" android:maxSdkVersion="32" />',
        },
        {
            name: 'android.permission.WAKE_LOCK',
            tag: '    <uses-permission android:name="android.permission.WAKE_LOCK" />',
        },
        {
            name: 'android.permission.FOREGROUND_SERVICE',
            tag: '    <uses-permission android:name="android.permission.FOREGROUND_SERVICE" />',
        },
        {
            name: 'android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK',
            tag: '    <uses-permission android:name="android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK" />',
        },
        {
            // LAN sync downloads keep running with the screen off.
            name: 'android.permission.FOREGROUND_SERVICE_DATA_SYNC',
            tag: '    <uses-permission android:name="android.permission.FOREGROUND_SERVICE_DATA_SYNC" />',
        },
        {
            name: 'android.permission.POST_NOTIFICATIONS',
            tag: '    <uses-permission android:name="android.permission.POST_NOTIFICATIONS" />',
        },
        {
            name: 'android.permission.REQUEST_INSTALL_PACKAGES',
            tag: '    <uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES" />',
        },
        {
            // Android 17 (API 37): LAN sync needs the runtime local-network permission.
            name: 'android.permission.ACCESS_LOCAL_NETWORK',
            tag: '    <uses-permission android:name="android.permission.ACCESS_LOCAL_NETWORK" />',
        },
        {
            // mDNS discovery: Wi-Fi state read + inbound multicast reception.
            name: 'android.permission.ACCESS_WIFI_STATE',
            tag: '    <uses-permission android:name="android.permission.ACCESS_WIFI_STATE" />',
        },
        {
            name: 'android.permission.CHANGE_WIFI_MULTICAST_STATE',
            tag: '    <uses-permission android:name="android.permission.CHANGE_WIFI_MULTICAST_STATE" />',
        },
    ];

    const missingPermissions = permissions
        .filter((perm) => !manifest.includes(`android:name="${perm.name}"`))
        .map((perm) => perm.tag);

    if (missingPermissions.length > 0) {
        const applicationIdx = manifest.indexOf('<application');
        if (applicationIdx === -1) {
            throw new Error('Could not locate <application> tag in AndroidManifest.xml');
        }
        manifest =
            manifest.slice(0, applicationIdx) +
            missingPermissions.join('\n') +
            '\n\n    ' +
            manifest.slice(applicationIdx);
    }

    if (!manifest.includes('android:name=".SyncForegroundService"')) {
        const syncServiceBlock = [
            '        <service',
            '            android:name=".SyncForegroundService"',
            '            android:foregroundServiceType="dataSync"',
            '            android:exported="false" />',
        ].join('\n');

        const closingAppIdx = manifest.lastIndexOf('</application>');
        if (closingAppIdx === -1) {
            throw new Error('Could not locate </application> tag in AndroidManifest.xml');
        }
        manifest =
            manifest.slice(0, closingAppIdx) +
            syncServiceBlock +
            '\n    ' +
            manifest.slice(closingAppIdx);
    }

    if (manifest.includes('android:allowBackup="true"')) {
        manifest = manifest.replace('android:allowBackup="true"', 'android:allowBackup="false"');
    } else if (!manifest.includes('android:allowBackup=')) {
        // Keeps settings (sync token) and the pairing file out of cloud backups.
        const applicationIdx = manifest.indexOf('<application');
        if (applicationIdx === -1) {
            throw new Error('Could not locate <application> tag in AndroidManifest.xml');
        }
        const insertAt = applicationIdx + '<application'.length;
        manifest =
            manifest.slice(0, insertAt) +
            '\n        android:allowBackup="false"' +
            manifest.slice(insertAt);
    }

    if (!manifest.includes('android:name=".PlaybackForegroundService"')) {
        const serviceBlock = [
            '        <service',
            '            android:name=".PlaybackForegroundService"',
            '            android:foregroundServiceType="mediaPlayback"',
            '            android:exported="false" />',
        ].join('\n');

        const closingAppIdx = manifest.lastIndexOf('</application>');
        if (closingAppIdx === -1) {
            throw new Error('Could not locate </application> tag in AndroidManifest.xml');
        }
        manifest =
            manifest.slice(0, closingAppIdx) +
            serviceBlock +
            '\n    ' +
            manifest.slice(closingAppIdx);
    }

    if (!manifest.includes('androidx.core.content.FileProvider')) {
        const providerBlock = [
            '        <provider',
            '            android:name="androidx.core.content.FileProvider"',
            '            android:authorities="${applicationId}.fileprovider"',
            '            android:exported="false"',
            '            android:grantUriPermissions="true">',
            '            <meta-data',
            '                android:name="android.support.FILE_PROVIDER_PATHS"',
            '                android:resource="@xml/file_paths" />',
            '        </provider>',
        ].join('\n');

        const closingAppIdx = manifest.lastIndexOf('</application>');
        if (closingAppIdx === -1) {
            throw new Error('Could not locate </application> tag in AndroidManifest.xml');
        }
        manifest =
            manifest.slice(0, closingAppIdx) +
            providerBlock +
            '\n    ' +
            manifest.slice(closingAppIdx);
    }

    const xmlResDir = path.join(androidResDir, 'xml');
    fs.mkdirSync(xmlResDir, { recursive: true });
    const filePathsXml = `<?xml version="1.0" encoding="utf-8"?>
<paths xmlns:android="http://schemas.android.com/apk/res/android">
    <cache-path name="updates_cache" path="Updates/" />
    <files-path name="app_files" path="." />
</paths>
`;
    fs.writeFileSync(path.join(xmlResDir, 'file_paths.xml'), filePathsXml, 'utf8');
    console.log(`[patch-android] Wrote ${path.relative(repoRoot, path.join(xmlResDir, 'file_paths.xml'))}`);

    fs.writeFileSync(manifestPath, manifest, 'utf8');
    console.log(`[patch-android] Patched ${path.relative(repoRoot, manifestPath)}`);
}

function patchKotlinSources() {
    const mainActivityPath = findMainActivity(javaRootDir);
    if (!mainActivityPath) {
        throw new Error(`MainActivity.kt not found under ${javaRootDir}`);
    }

    const existingMain = fs.readFileSync(mainActivityPath, 'utf8');
    const pkgMatch = existingMain.match(/^\s*package\s+([A-Za-z0-9_.]+)/m);
    const packageName = pkgMatch ? pkgMatch[1] : 'com.dbqp01.dafhi';
    const packageDir = path.dirname(mainActivityPath);

    const servicePath = path.join(packageDir, 'PlaybackForegroundService.kt');
    const syncServicePath = path.join(packageDir, 'SyncForegroundService.kt');
    const serviceSource = `package ${packageName}

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import java.io.File

class PlaybackForegroundService : Service() {
    companion object {
        const val CHANNEL_ID = "dafhi_playback_channel"
        const val NOTIFICATION_ID = 1001

        const val ACTION_UPDATE = "${packageName}.ACTION_UPDATE_PLAYBACK"
        const val ACTION_STOP = "${packageName}.ACTION_STOP_PLAYBACK_SERVICE"
        const val ACTION_MEDIA_PREV = "${packageName}.ACTION_MEDIA_PREV"
        const val ACTION_MEDIA_TOGGLE = "${packageName}.ACTION_MEDIA_TOGGLE"
        const val ACTION_MEDIA_NEXT = "${packageName}.ACTION_MEDIA_NEXT"

        const val EXTRA_TITLE = "title"
        const val EXTRA_ARTIST = "artist"
        const val EXTRA_ALBUM = "album"
        const val EXTRA_ARTWORK_PATH = "artwork_path"
        const val EXTRA_IS_PLAYING = "is_playing"
        const val EXTRA_IS_PAUSED = "is_paused"
        const val EXTRA_POSITION_MS = "position_ms"
        const val EXTRA_DURATION_MS = "duration_ms"

        private const val NATIVE_ACTION_PLAY = 1
        private const val NATIVE_ACTION_PAUSE = 2
        private const val NATIVE_ACTION_TOGGLE = 3
        private const val NATIVE_ACTION_STOP = 4
        private const val NATIVE_ACTION_NEXT = 5
        private const val NATIVE_ACTION_PREVIOUS = 6
        private const val NATIVE_ACTION_SEEK = 7

        private const val SUPPORTED_ACTIONS =
            PlaybackState.ACTION_PLAY or
                PlaybackState.ACTION_PAUSE or
                PlaybackState.ACTION_PLAY_PAUSE or
                PlaybackState.ACTION_SKIP_TO_NEXT or
                PlaybackState.ACTION_SKIP_TO_PREVIOUS or
                PlaybackState.ACTION_SEEK_TO or
                PlaybackState.ACTION_STOP

        @JvmStatic
        external fun nativeOnMediaAction(action: Int, seekMs: Long)

        // Live instance: updates go straight to it instead of startForegroundService(),
        // which Android 12+ rejects from the background (e.g. resuming after Instagram).
        @Volatile
        private var instance: PlaybackForegroundService? = null
        private val mainHandler = Handler(Looper.getMainLooper())

        private fun safeNativeAction(action: Int, seekMs: Long) {
            try {
                nativeOnMediaAction(action, seekMs)
            } catch (_: Throwable) {
                // Ignore if native library is not loaded yet or shutting down.
            }
        }

        @JvmStatic
        fun updateFromRust(
            context: Context,
            title: String,
            artist: String,
            album: String,
            artworkPath: String,
            isPlaying: Boolean,
            isPaused: Boolean,
            positionMs: Long,
            durationMs: Long,
        ) {
            try {
                val appCtx = context.applicationContext ?: context
                val intent = Intent(appCtx, PlaybackForegroundService::class.java).apply {
                    action = if (!isPlaying && !isPaused) ACTION_STOP else ACTION_UPDATE
                    putExtra(EXTRA_TITLE, title)
                    putExtra(EXTRA_ARTIST, artist)
                    putExtra(EXTRA_ALBUM, album)
                    putExtra(EXTRA_ARTWORK_PATH, artworkPath)
                    putExtra(EXTRA_IS_PLAYING, isPlaying)
                    putExtra(EXTRA_IS_PAUSED, isPaused)
                    putExtra(EXTRA_POSITION_MS, positionMs)
                    putExtra(EXTRA_DURATION_MS, durationMs)
                }

                val live = instance
                if (live != null) {
                    mainHandler.post { live.onStartCommand(intent, 0, 0) }
                } else if (isPlaying) {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        appCtx.startForegroundService(intent)
                    } else {
                        appCtx.startService(intent)
                    }
                } else if (isPaused) {
                    // A restored-but-paused session has no live service yet. The app is
                    // foregrounded at restore time, so a plain start is allowed and avoids
                    // the startForeground() deadline of startForegroundService().
                    appCtx.startService(intent)
                }
            } catch (_: Throwable) {
                // Gracefully ignore OS background/foreground service restrictions.
            }
        }
    }

    private var mediaSession: MediaSession? = null
    private var audioManager: AudioManager? = null
    private var audioFocusRequest: AudioFocusRequest? = null
    private var hasAudioFocus = false
    private var noisyReceiverRegistered = false

    private var currentTitle = "Ciacco"
    private var currentArtist = ""
    private var currentAlbum = ""
    private var currentArtworkPath = ""
    private var cachedArtworkPath = ""
    private var cachedArtworkBitmap: Bitmap? = null
    private var currentIsPlaying = false
    private var currentIsPaused = false
    private var currentPositionMs = 0L
    private var currentDurationMs = 0L
    private var pausedByTransientFocusLoss = false

    private val audioFocusListener = AudioManager.OnAudioFocusChangeListener { focusChange ->
        when (focusChange) {
            AudioManager.AUDIOFOCUS_LOSS -> {
                hasAudioFocus = false
                pausedByTransientFocusLoss = false
                if (currentIsPlaying) {
                    safeNativeAction(NATIVE_ACTION_PAUSE, 0L)
                }
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                // Notification sounds: keep playing, the system ducks us. Pausing here muted music on every ping.
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                if (currentIsPlaying) {
                    pausedByTransientFocusLoss = true
                    safeNativeAction(NATIVE_ACTION_PAUSE, 0L)
                }
            }
            AudioManager.AUDIOFOCUS_GAIN -> {
                hasAudioFocus = true
                if (pausedByTransientFocusLoss && currentIsPaused) {
                    pausedByTransientFocusLoss = false
                    safeNativeAction(NATIVE_ACTION_PLAY, 0L)
                }
            }
        }
    }

    private val becomingNoisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY && currentIsPlaying) {
                pausedByTransientFocusLoss = false
                safeNativeAction(NATIVE_ACTION_PAUSE, 0L)
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        createNotificationChannel()
        audioManager = getSystemService(Context.AUDIO_SERVICE) as? AudioManager

        try {
            val session = MediaSession(this, "CiaccoMediaSession")
            session.setCallback(object : MediaSession.Callback() {
                override fun onPlay() {
                    pausedByTransientFocusLoss = false
                    safeNativeAction(NATIVE_ACTION_PLAY, 0L)
                }

                override fun onPause() {
                    pausedByTransientFocusLoss = false
                    safeNativeAction(NATIVE_ACTION_PAUSE, 0L)
                }

                override fun onSkipToNext() {
                    safeNativeAction(NATIVE_ACTION_NEXT, 0L)
                }

                override fun onSkipToPrevious() {
                    safeNativeAction(NATIVE_ACTION_PREVIOUS, 0L)
                }

                override fun onSeekTo(pos: Long) {
                    safeNativeAction(NATIVE_ACTION_SEEK, pos)
                }

                override fun onStop() {
                    pausedByTransientFocusLoss = false
                    safeNativeAction(NATIVE_ACTION_STOP, 0L)
                }
            })
            mediaSession = session
        } catch (_: Throwable) {
            mediaSession = null
        }

        try {
            val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                registerReceiver(becomingNoisyReceiver, filter, Context.RECEIVER_NOT_EXPORTED)
            } else {
                registerReceiver(becomingNoisyReceiver, filter)
            }
            noisyReceiverRegistered = true
        } catch (_: Throwable) {
            noisyReceiverRegistered = false
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_MEDIA_PREV -> {
                safeNativeAction(NATIVE_ACTION_PREVIOUS, 0L)
                return START_NOT_STICKY
            }
            ACTION_MEDIA_TOGGLE -> {
                pausedByTransientFocusLoss = false
                safeNativeAction(NATIVE_ACTION_TOGGLE, 0L)
                return START_NOT_STICKY
            }
            ACTION_MEDIA_NEXT -> {
                safeNativeAction(NATIVE_ACTION_NEXT, 0L)
                return START_NOT_STICKY
            }
            ACTION_STOP -> {
                handleStop()
                return START_NOT_STICKY
            }
        }

        if (intent != null && intent.hasExtra(EXTRA_IS_PLAYING)) {
            currentTitle = intent.getStringExtra(EXTRA_TITLE)?.takeIf { it.isNotBlank() } ?: "Ciacco"
            currentArtist = intent.getStringExtra(EXTRA_ARTIST) ?: ""
            currentAlbum = intent.getStringExtra(EXTRA_ALBUM) ?: ""
            currentArtworkPath = intent.getStringExtra(EXTRA_ARTWORK_PATH) ?: ""
            currentIsPlaying = intent.getBooleanExtra(EXTRA_IS_PLAYING, false)
            currentIsPaused = intent.getBooleanExtra(EXTRA_IS_PAUSED, false)
            currentPositionMs = intent.getLongExtra(EXTRA_POSITION_MS, 0L)
            currentDurationMs = intent.getLongExtra(EXTRA_DURATION_MS, 0L)
        }

        if (!currentIsPlaying && !currentIsPaused) {
            handleStop()
            return START_NOT_STICKY
        }

        val artworkBitmap = loadArtworkBitmap(currentArtworkPath)
        updateMediaSession(artworkBitmap)
        val notification = buildMediaNotification(artworkBitmap)

        if (currentIsPlaying) {
            requestAudioFocus()
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    startForeground(
                        NOTIFICATION_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
                    )
                } else {
                    startForeground(NOTIFICATION_ID, notification)
                }
            } catch (_: Throwable) {
                // Gracefully ignore OEM foreground restrictions.
            }
            return START_STICKY
        } else if (pausedByTransientFocusLoss) {
            // Paused by another app (call, video): stay foreground so the auto-resume on focus gain
            // isn't blocked by background-start limits and the media card keeps tracking state.
            try {
                getSystemService(NotificationManager::class.java)?.notify(NOTIFICATION_ID, notification)
            } catch (_: Throwable) {
                // Ignore notification update errors.
            }
            return START_STICKY
        } else {
            // Paused: detach from foreground so the media card stays visible on the lock
            // screen / notification shade and can be resumed or dismissed cleanly.
            try {
                val manager = getSystemService(NotificationManager::class.java)
                manager?.notify(NOTIFICATION_ID, notification)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                    stopForeground(STOP_FOREGROUND_DETACH)
                } else {
                    @Suppress("DEPRECATION")
                    stopForeground(false)
                }
            } catch (_: Throwable) {
                // Ignore notification update errors.
            }
            return START_NOT_STICKY
        }
    }

    override fun onDestroy() {
        instance = null
        abandonAudioFocus()
        if (noisyReceiverRegistered) {
            try {
                unregisterReceiver(becomingNoisyReceiver)
            } catch (_: Throwable) {
                // Ignore receiver unregister errors.
            }
            noisyReceiverRegistered = false
        }
        try {
            getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
        } catch (_: Throwable) {
            // Ignore notification cleanup errors.
        }
        try {
            mediaSession?.isActive = false
            mediaSession?.release()
        } catch (_: Throwable) {
            // Ignore release errors.
        }
        mediaSession = null
        cachedArtworkBitmap = null
        super.onDestroy()
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // Swiped away from Recents: keep playing if music was playing, but end a paused
        // session instead of leaving the process and a stale media card alive.
        if (!currentIsPlaying) {
            handleStop()
        }
        super.onTaskRemoved(rootIntent)
    }

    private fun handleStop() {
        currentIsPlaying = false
        currentIsPaused = false
        pausedByTransientFocusLoss = false
        abandonAudioFocus()
        try {
            val stoppedState = PlaybackState.Builder()
                .setActions(SUPPORTED_ACTIONS)
                .setState(PlaybackState.STATE_STOPPED, 0L, 0f)
                .build()
            mediaSession?.setPlaybackState(stoppedState)
            mediaSession?.isActive = false
        } catch (_: Throwable) {
            // Ignore session cleanup errors.
        }
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                stopForeground(STOP_FOREGROUND_REMOVE)
            } else {
                @Suppress("DEPRECATION")
                stopForeground(true)
            }
        } catch (_: Throwable) {
            // Ignore stopForeground errors.
        }
        try {
            // A paused session detached from foreground keeps its notification outside
            // STOP_FOREGROUND_REMOVE, so cancel it explicitly as well.
            getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
        } catch (_: Throwable) {
            // Ignore notification cleanup errors.
        }
        stopSelf()
    }

    private fun loadArtworkBitmap(path: String): Bitmap? {
        if (path.isBlank()) {
            cachedArtworkPath = ""
            cachedArtworkBitmap = null
            return null
        }
        if (path == cachedArtworkPath) {
            return cachedArtworkBitmap
        }
        cachedArtworkPath = path
        cachedArtworkBitmap = try {
            val file = File(path)
            if (file.isFile && file.canRead()) {
                // Indexed covers are already small, but a legacy/absolute artwork path can
                // point at source art: sample it down to notification size before decoding.
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(path, bounds)
                var sample = 1
                while (bounds.outWidth / sample > 512 || bounds.outHeight / sample > 512) {
                    sample *= 2
                }
                BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = sample })
            } else {
                null
            }
        } catch (_: Throwable) {
            null
        }
        return cachedArtworkBitmap
    }

    private fun updateMediaSession(artworkBitmap: Bitmap?) {
        val session = mediaSession ?: return
        try {
            val metadataBuilder = MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, currentTitle)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, currentArtist)
                .putString(MediaMetadata.METADATA_KEY_ALBUM, currentAlbum)
                .putLong(MediaMetadata.METADATA_KEY_DURATION, currentDurationMs)
            if (artworkBitmap != null) {
                metadataBuilder.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, artworkBitmap)
            }
            session.setMetadata(metadataBuilder.build())

            val stateCode = when {
                currentIsPlaying -> PlaybackState.STATE_PLAYING
                currentIsPaused -> PlaybackState.STATE_PAUSED
                else -> PlaybackState.STATE_STOPPED
            }
            val speed = if (currentIsPlaying) 1.0f else 0.0f
            val playbackState = PlaybackState.Builder()
                .setActions(SUPPORTED_ACTIONS)
                .setState(stateCode, currentPositionMs, speed)
                .build()
            session.setPlaybackState(playbackState)
            session.isActive = currentIsPlaying || currentIsPaused
        } catch (_: Throwable) {
            // Ignore MediaSession update errors.
        }
    }

    private fun buildMediaNotification(artworkBitmap: Bitmap?): Notification {
        val launchIntent = Intent(this, MainActivity::class.java).apply {
            this.flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            launchIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        val prevIntent = PendingIntent.getService(
            this,
            101,
            Intent(this, PlaybackForegroundService::class.java).apply { action = ACTION_MEDIA_PREV },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val toggleIntent = PendingIntent.getService(
            this,
            102,
            Intent(this, PlaybackForegroundService::class.java).apply { action = ACTION_MEDIA_TOGGLE },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val nextIntent = PendingIntent.getService(
            this,
            103,
            Intent(this, PlaybackForegroundService::class.java).apply { action = ACTION_MEDIA_NEXT },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        val toggleIconRes = if (currentIsPlaying) {
            android.R.drawable.ic_media_pause
        } else {
            android.R.drawable.ic_media_play
        }
        val toggleLabel = if (currentIsPlaying) "Pause" else "Play"

        val prevAction = Notification.Action.Builder(
            Icon.createWithResource(this, android.R.drawable.ic_media_previous),
            "Previous",
            prevIntent,
        ).build()
        val toggleAction = Notification.Action.Builder(
            Icon.createWithResource(this, toggleIconRes),
            toggleLabel,
            toggleIntent,
        ).build()
        val nextAction = Notification.Action.Builder(
            Icon.createWithResource(this, android.R.drawable.ic_media_next),
            "Next",
            nextIntent,
        ).build()

        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }

        val mediaStyle = Notification.MediaStyle()
            .setShowActionsInCompactView(0, 1, 2)
        mediaSession?.sessionToken?.let { token ->
            mediaStyle.setMediaSession(token)
        }

        builder
            .setContentTitle(currentTitle)
            .setContentText(currentArtist.ifBlank { currentAlbum.ifBlank { "Ciacco" } })
            .setSubText(currentAlbum.takeIf { it.isNotBlank() && currentArtist.isNotBlank() })
            .setSmallIcon(applicationInfo.icon)
            .setContentIntent(contentIntent)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setOngoing(currentIsPlaying)
            .setShowWhen(false)
            .addAction(prevAction)
            .addAction(toggleAction)
            .addAction(nextAction)
            .setStyle(mediaStyle)

        if (artworkBitmap != null) {
            builder.setLargeIcon(artworkBitmap)
        }

        return builder.build()
    }

    private fun requestAudioFocus() {
        if (hasAudioFocus) return
        val manager = audioManager ?: return
        try {
            val result = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val req = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                    .setAudioAttributes(
                        AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                            .build(),
                    )
                    .setOnAudioFocusChangeListener(audioFocusListener)
                    .build()
                audioFocusRequest = req
                manager.requestAudioFocus(req)
            } else {
                @Suppress("DEPRECATION")
                manager.requestAudioFocus(
                    audioFocusListener,
                    AudioManager.STREAM_MUSIC,
                    AudioManager.AUDIOFOCUS_GAIN,
                )
            }
            hasAudioFocus = result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        } catch (_: Throwable) {
            hasAudioFocus = false
        }
    }

    private fun abandonAudioFocus() {
        val manager = audioManager ?: return
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                audioFocusRequest?.let { manager.abandonAudioFocusRequest(it) }
                audioFocusRequest = null
            } else {
                @Suppress("DEPRECATION")
                manager.abandonAudioFocus(audioFocusListener)
            }
        } catch (_: Throwable) {
            // Ignore audio focus errors.
        }
        hasAudioFocus = false
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "Ciacco Playback",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "Media playback controls and background audio persistence"
                setShowBadge(false)
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
            }
            val manager = getSystemService(NotificationManager::class.java)
            manager?.createNotificationChannel(channel)
        }
    }
}
`;

    const mainActivitySource = `package ${packageName}

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import android.view.View
import android.view.WindowManager
import android.webkit.WebView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.core.content.FileProvider
import java.io.File
import java.lang.ref.WeakReference

class MainActivity : TauriActivity() {
    private var webView: WebView? = null
    private var pendingApkPath: String? = null

    companion object {
        private const val AUDIO_PERMISSION_REQUEST_CODE = 1001
        private const val INSTALL_UNKNOWN_APPS_REQUEST_CODE = 1002

        @Volatile
        private var currentActivity: WeakReference<MainActivity>? = null

        private var multicastLock: WifiManager.MulticastLock? = null

        @JvmStatic
        fun installApk(path: String) {
            currentActivity?.get()?.launchApkInstaller(path)
        }

        // Called by name from Rust (sync/discovery.rs) around mDNS discovery. It must be
        // static: ndk_context exposes the Application context, not this Activity.
        @JvmStatic
        fun setMulticastLock(enable: Boolean) {
            try {
                if (enable) {
                    if (multicastLock?.isHeld != true) {
                        val activity = currentActivity?.get() ?: return
                        val wifi =
                            activity.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
                        multicastLock = wifi?.createMulticastLock("ciacco-mdns")?.also { lock ->
                            lock.setReferenceCounted(false)
                            lock.acquire()
                        }
                    }
                } else {
                    multicastLock?.takeIf { it.isHeld }?.release()
                    multicastLock = null
                }
            } catch (_: Throwable) {
                // Best-effort: networks that deliver multicast anyway still work without it.
            }
        }

        init {
            try {
                System.loadLibrary("c++_shared")
            } catch (_: Throwable) {
                // Ignore if already loaded or unavailable in test environments.
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        currentActivity = WeakReference(this)
        enableEdgeToEdge()
        requestAudioPermissions()
        // Back first closes whatever the app has open (JS answers "true"); at the root the
        // task goes to the background like Spotify instead of finishing and killing playback.
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                val wv = webView
                if (wv == null) {
                    moveTaskToBack(true)
                    return
                }
                wv.evaluateJavascript("(window.__dpBack && window.__dpBack()) === true") { result ->
                    if (result != "true") moveTaskToBack(true)
                }
            }
        })
    }

    override fun onResume() {
        super.onResume()
        currentActivity = WeakReference(this)
    }

    override fun onDestroy() {
        if (currentActivity?.get() === this) {
            currentActivity = null
        }
        super.onDestroy()
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == INSTALL_UNKNOWN_APPS_REQUEST_CODE) {
            val pending = pendingApkPath
            pendingApkPath = null
            if (pending != null && (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || packageManager.canRequestPackageInstalls())) {
                launchApkInstaller(pending)
            }
        }
    }

    fun launchApkInstaller(path: String) {
        runOnUiThread {
            try {
                val apkFile = File(path)
                if (!apkFile.isFile) {
                    Log.e("CiaccoUpdater", "Downloaded APK file does not exist: $path")
                    Toast.makeText(this, "Update APK file not found.", Toast.LENGTH_LONG).show()
                    return@runOnUiThread
                }

                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !packageManager.canRequestPackageInstalls()) {
                    pendingApkPath = path
                    val settingsIntent = Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:$packageName"),
                    )
                    @Suppress("DEPRECATION")
                    startActivityForResult(settingsIntent, INSTALL_UNKNOWN_APPS_REQUEST_CODE)
                    return@runOnUiThread
                }

                val apkUri = FileProvider.getUriForFile(
                    this,
                    "\${packageName}.fileprovider",
                    apkFile,
                )
                val installIntent = Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(apkUri, "application/vnd.android.package-archive")
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                startActivity(installIntent)
            } catch (err: Throwable) {
                Log.e("CiaccoUpdater", "Failed to launch APK installer for $path", err)
                val detail = err.localizedMessage?.takeIf { it.isNotBlank() } ?: err.javaClass.simpleName
                Toast.makeText(this, "Unable to launch installer: $detail", Toast.LENGTH_LONG).show()
            }
        }
    }

    override fun onWebViewCreate(webView: WebView) {
        this.webView = webView
    }

    // Draw behind the status bar and into the notch; the web CSS pads content with
    // env(safe-area-inset-top), so the notch area shows the app surface instead of a black strip.
    private fun enableEdgeToEdge() {
        window.statusBarColor = Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.setDecorFitsSystemWindows(false)
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility =
                window.decorView.systemUiVisibility or
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                    View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val attrs = window.attributes
            attrs.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            window.attributes = attrs
        }
    }

    // No stop on destroy: the foreground service owns playback, so closing or swiping the UI
    // away keeps the music going. The service stops itself when playback stops.

    private fun requestAudioPermissions() {
        val needed = mutableListOf<String>()
        // API 37 literal (not Manifest.permission.*) because compileSdk may not define it yet.
        if (Build.VERSION.SDK_INT >= 37 &&
            checkSelfPermission("android.permission.ACCESS_LOCAL_NETWORK") != PackageManager.PERMISSION_GRANTED
        ) {
            needed.add("android.permission.ACCESS_LOCAL_NETWORK")
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (checkSelfPermission(Manifest.permission.READ_MEDIA_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                needed.add(Manifest.permission.READ_MEDIA_AUDIO)
            }
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                needed.add(Manifest.permission.POST_NOTIFICATIONS)
            }
        } else {
            if (checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED) {
                needed.add(Manifest.permission.READ_EXTERNAL_STORAGE)
            }
        }

        if (needed.isNotEmpty()) {
            requestPermissions(needed.toTypedArray(), AUDIO_PERMISSION_REQUEST_CODE)
        }
    }
}
`;

    const syncServiceSource = `package ${packageName}

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * Keeps a LAN music sync transfer alive while the screen is off or the WebView
 * is destroyed. Rust drives it through updateSyncFromRust/stopSyncFromRust; the
 * "Detener" action cancels the running transfer, and the service stops itself
 * when Rust reports the terminal progress event.
 */
class SyncForegroundService : Service() {
    companion object {
        const val CHANNEL_ID = "dafhi_sync_channel"
        const val NOTIFICATION_ID = 1002

        const val ACTION_UPDATE = "${packageName}.ACTION_UPDATE_SYNC"
        const val ACTION_STOP = "${packageName}.ACTION_STOP_SYNC_SERVICE"

        private const val EXTRA_TITLE = "title"
        private const val EXTRA_TEXT = "text"
        private const val EXTRA_PROGRESS = "progress"
        private const val EXTRA_INDETERMINATE = "indeterminate"

        @JvmStatic
        external fun nativeOnCancel()

        @Volatile
        private var instance: SyncForegroundService? = null

        // A terminal event can arrive while startForegroundService() is still
        // queued. Stopping there would crash the process (Service never called
        // startForeground), so onStartCommand stops it right after promoting.
        @Volatile
        private var stopPending = false

        private fun safeNativeCancel() {
            try {
                nativeOnCancel()
            } catch (_: Throwable) {
                // Native library not loaded yet or shutting down.
            }
        }

        @JvmStatic
        fun updateSyncFromRust(
            context: Context,
            title: String,
            text: String,
            progress: Int,
            indeterminate: Boolean,
        ) {
            try {
                val appCtx = context.applicationContext ?: context
                val intent = Intent(appCtx, SyncForegroundService::class.java).apply {
                    action = ACTION_UPDATE
                    putExtra(EXTRA_TITLE, title)
                    putExtra(EXTRA_TEXT, text)
                    putExtra(EXTRA_PROGRESS, progress)
                    putExtra(EXTRA_INDETERMINATE, indeterminate)
                }
                val live = instance
                if (live != null) {
                    live.onStartCommand(intent, 0, 0)
                } else {
                    stopPending = false
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        appCtx.startForegroundService(intent)
                    } else {
                        appCtx.startService(intent)
                    }
                }
            } catch (_: Throwable) {
                // Ignore OS background/foreground service restrictions.
            }
        }

        @JvmStatic
        fun stopSyncFromRust(context: Context) {
            try {
                val live = instance
                if (live != null && live.promoted) {
                    live.handleStop()
                } else {
                    // Never stopService()/stopSelf() before startForeground();
                    // Android kills the process for it.
                    stopPending = true
                }
            } catch (_: Throwable) {
                // Ignore cleanup errors.
            }
        }
    }

    private var wakeLock: PowerManager.WakeLock? = null

    @Volatile
    private var promoted = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        createNotificationChannel()
        try {
            val power = getSystemService(Context.POWER_SERVICE) as? PowerManager
            // A foreground service alone does not keep the CPU awake; without
            // this the transfer freezes once the screen turns off.
            wakeLock = power?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Ciacco:Sync")?.apply {
                setReferenceCounted(false)
                acquire(6 * 60 * 60 * 1000L)
            }
        } catch (_: Throwable) {
            wakeLock = null
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            // Rust polls the cancel flag every ~250 ms; keep the process
            // protected until it reports the terminal event, which calls stopSyncFromRust.
            safeNativeCancel()
            try {
                getSystemService(NotificationManager::class.java)?.notify(
                    NOTIFICATION_ID,
                    buildNotification("Sincronizando música", "Cancelando…", 0, true),
                )
            } catch (_: Throwable) {
                // Ignore notification update errors.
            }
            return START_NOT_STICKY
        }

        val title = intent?.getStringExtra(EXTRA_TITLE) ?: "Sincronizando música"
        val text = intent?.getStringExtra(EXTRA_TEXT) ?: ""
        val progress = intent?.getIntExtra(EXTRA_PROGRESS, 0) ?: 0
        val indeterminate = intent?.getBooleanExtra(EXTRA_INDETERMINATE, false) ?: false

        try {
            val notification = buildNotification(title, text, progress, indeterminate)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (_: Throwable) {
            // Ignore OEM foreground restrictions.
        }
        promoted = true
        if (stopPending) {
            stopPending = false
            handleStop()
        }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        // Android 15+ caps dataSync at 6 h/day; without stopping here the OS
        // kills the app with RemoteServiceException.
        safeNativeCancel()
        handleStop()
    }

    override fun onDestroy() {
        instance = null
        try {
            wakeLock?.release()
        } catch (_: Throwable) {
            // Ignore wake lock release errors.
        }
        wakeLock = null
        try {
            getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
        } catch (_: Throwable) {
            // Ignore notification cleanup errors.
        }
        super.onDestroy()
    }

    private fun handleStop() {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                stopForeground(STOP_FOREGROUND_REMOVE)
            } else {
                @Suppress("DEPRECATION")
                stopForeground(true)
            }
        } catch (_: Throwable) {
            // Ignore stopForeground errors.
        }
        try {
            getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
        } catch (_: Throwable) {
            // Ignore notification cleanup errors.
        }
        stopSelf()
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "Sincronización",
                NotificationManager.IMPORTANCE_LOW,
            )
            channel.setShowBadge(false)
            getSystemService(NotificationManager::class.java)?.createNotificationChannel(channel)
        }
    }

    private fun buildNotification(
        title: String,
        text: String,
        progress: Int,
        indeterminate: Boolean,
    ): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL_ID)
        } else {
            Notification.Builder(this)
        }
        builder
            .setContentTitle(title)
            .setContentText(text)
            .setSmallIcon(applicationInfo.icon)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(contentIntent())
            .addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(this, android.R.drawable.ic_menu_close_clear_cancel),
                    "Detener",
                    stopIntent(),
                ).build(),
            )
        if (indeterminate) {
            builder.setProgress(0, 0, true)
        } else {
            builder.setProgress(100, progress.coerceIn(0, 100), false)
        }
        return builder.build()
    }

    private fun contentIntent(): PendingIntent? = try {
        val launch = packageManager.getLaunchIntentForPackage(packageName)
        if (launch == null) {
            null
        } else {
            PendingIntent.getActivity(
                this,
                0,
                launch,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }
    } catch (_: Throwable) {
        null
    }

    private fun stopIntent(): PendingIntent = PendingIntent.getService(
        this,
        1,
        Intent(this, SyncForegroundService::class.java).apply { action = ACTION_STOP },
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
}
`;

    fs.writeFileSync(servicePath, serviceSource, 'utf8');
    fs.writeFileSync(syncServicePath, syncServiceSource, 'utf8');
    fs.writeFileSync(mainActivityPath, mainActivitySource, 'utf8');
    console.log(`[patch-android] Wrote ${path.relative(repoRoot, servicePath)}`);
    console.log(`[patch-android] Wrote ${path.relative(repoRoot, syncServicePath)}`);
    console.log(`[patch-android] Updated ${path.relative(repoRoot, mainActivityPath)}`);
}

function patchGradleSigning() {
    if (!fs.existsSync(gradleAppPath)) {
        throw new Error(`build.gradle.kts not found at ${gradleAppPath}`);
    }

    let gradle = fs.readFileSync(gradleAppPath, 'utf8');
    if (gradle.includes('DAFHI_RELEASE_SIGNING')) {
        console.log('[patch-android] Release signing already patched');
        return;
    }

    const buildTypesMarker = '    buildTypes {';
    const buildTypesIdx = gradle.indexOf(buildTypesMarker);
    if (buildTypesIdx === -1) {
        throw new Error('Could not locate buildTypes block in app/build.gradle.kts');
    }

    const signingBlock = `    // DAFHI_RELEASE_SIGNING: signed from CI env vars; absent locally, the release stays unsigned.
    val dafhiReleaseKeystore = System.getenv("ANDROID_RELEASE_KEYSTORE_PATH")
    if (!dafhiReleaseKeystore.isNullOrBlank()) {
        signingConfigs {
            create("release") {
                storeFile = file(dafhiReleaseKeystore)
                storePassword = System.getenv("ANDROID_RELEASE_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_RELEASE_KEY_ALIAS") ?: "dafhi"
                keyPassword =
                    System.getenv("ANDROID_RELEASE_KEY_PASSWORD")
                        ?: System.getenv("ANDROID_RELEASE_KEYSTORE_PASSWORD")
                storeType = "PKCS12"
            }
        }
    }
    buildTypes {`;

    gradle =
        gradle.slice(0, buildTypesIdx) +
        signingBlock +
        gradle.slice(buildTypesIdx + buildTypesMarker.length);

    const releaseMarker = 'getByName("release") {';
    const releaseIdx = gradle.indexOf(releaseMarker);
    if (releaseIdx === -1) {
        throw new Error('Could not locate release build type in app/build.gradle.kts');
    }
    const signingConfigLine = `\n            if (!dafhiReleaseKeystore.isNullOrBlank()) {
                signingConfig = signingConfigs.getByName("release")
            }`;
    const insertAt = releaseIdx + releaseMarker.length;
    gradle = gradle.slice(0, insertAt) + signingConfigLine + gradle.slice(insertAt);

    fs.writeFileSync(gradleAppPath, gradle, 'utf8');
    console.log(
        `[patch-android] Added release signing to ${path.relative(repoRoot, gradleAppPath)}`,
    );
}

function patchProguardKeepRules() {
    const proguardPath = path.join(path.dirname(gradleAppPath), 'proguard-rules.pro');
    // R8 only sees Java/Kotlin callers. updateFromRust is called by name from Rust
    // (src-tauri/src/audio/media_controls.rs), so the release build would strip it.
    // Explicit <init> keeps: AGP 9 no longer implies them for `-keep class` (see
    // patchGradleProperties).
    const keepRules = [
        '-keep class com.dbqp01.dafhi.PlaybackForegroundService { *; <init>(); }',
        '-keep class com.dbqp01.dafhi.PlaybackForegroundService$Companion { *; }',
        '-keep class com.dbqp01.dafhi.SyncForegroundService { *; <init>(); }',
        '-keep class com.dbqp01.dafhi.SyncForegroundService$Companion { *; }',
        '-keep class com.dbqp01.dafhi.MainActivity { *; <init>(); }',
        '-keep class com.dbqp01.dafhi.MainActivity$Companion { *; }',
        // ML Kit resolves its barcode providers reflectively; without these the
        // release build NPEs inside BarcodeScanning.getClient (mlkit#1007).
        '-keep class com.google.mlkit.** { *; <init>(); }',
        '-keep class com.google.android.gms.internal.mlkit_vision_barcode.** { *; <init>(); }',
        '-keep class com.google.android.gms.internal.mlkit_vision_barcode_bundled.** { *; <init>(); }',
    ];

    const existing = fs.existsSync(proguardPath) ? fs.readFileSync(proguardPath, 'utf8') : '';
    const missingRules = keepRules.filter((rule) => !existing.includes(rule));
    if (missingRules.length === 0) {
        console.log('[patch-android] ProGuard keep rules already present');
        return;
    }

    fs.writeFileSync(proguardPath, `${existing.trimEnd()}\n${missingRules.join('\n')}\n`, 'utf8');
    console.log(`[patch-android] Added R8 keep rules to ${path.relative(repoRoot, proguardPath)}`);
}

function patchGradleProperties() {
    const propertiesPath = path.join(repoRoot, 'src-tauri', 'gen', 'android', 'gradle.properties');
    const property = 'android.r8.strictFullModeForKeepRules=false';
    const existing = fs.existsSync(propertiesPath) ? fs.readFileSync(propertiesPath, 'utf8') : '';
    if (existing.includes('android.r8.strictFullModeForKeepRules')) {
        console.log('[patch-android] strictFullModeForKeepRules already set');
        return;
    }
    // AGP 9 defaults this to true: `-keep class A` stops implying `-keep class A
    // { <init>(); }`, so libraries that instantiate kept classes reflectively
    // (ML Kit barcode providers) crash with a NullPointerException on scan.
    const block = `\n# AGP 9 strips default constructors that consumer keep rules assume.\n${property}\n`;
    fs.writeFileSync(propertiesPath, `${existing.trimEnd()}\n${block}`, 'utf8');
    console.log(`[patch-android] Set ${property} in ${path.relative(repoRoot, propertiesPath)}`);
}

patchIcons();
patchManifest();
patchKotlinSources();
patchGradleSigning();
patchProguardKeepRules();
patchGradleProperties();
