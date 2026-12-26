package dev.yoricamera.app.encoder

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import dev.yoricamera.app.protocol.YoriProtocol

/**
 * Hardware H.264 (`video/avc`) encoder consuming frames directly from Camera2 via
 * zero-copy `COLOR_FormatSurface` (`createInputSurface()`).
 *
 * Enforces mandatory low-latency parameters & API guards from AGENTS.md §2:
 * - KEY_I_FRAME_INTERVAL = 1
 * - KEY_LATENCY = 0 (API 26+ guard)
 * - KEY_MAX_B_FRAMES = 0 (API 29+ guard)
 */
class H264SurfaceEncoder(
    val width: Int,
    val height: Int,
    val fps: Int,
    initialBitrateBps: Int,
    private val onEncodedPacket: (data: ByteArray, length: Int, ptsUs: Long, flags: Int) -> Unit,
    private val onEncoderError: (String) -> Unit,
) {
    @Volatile
    var bitrateBps: Int = initialBitrateBps
        private set

    private val lock = Any()
    private var codec: MediaCodec? = null
    private var encoderThread: HandlerThread? = null
    private var stagingBuffer = ByteArray(128 * 1024)
    @Volatile
    private var started = false

    lateinit var inputSurface: Surface
        private set

    fun start() {
        val thread = HandlerThread("yoricamera-encoder").apply { start() }
        val handler = Handler(thread.looper)

        val mediaCodec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        try {
            mediaCodec.setCallback(createCallback(), handler)
            configureWithLowLatency(mediaCodec)
            val surface = mediaCodec.createInputSurface()
            mediaCodec.start()

            synchronized(lock) {
                encoderThread = thread
                codec = mediaCodec
                inputSurface = surface
                started = true
            }
            Log.i(TAG, "Started H.264 encoder: ${width}x${height} @ ${fps}fps, ${bitrateBps / 1_000_000}Mbps")
        } catch (e: Exception) {
            try {
                mediaCodec.release()
            } catch (_: Exception) {
            }
            thread.quitSafely()
            throw e
        }
    }

    private fun configureWithLowLatency(mediaCodec: MediaCodec) {
        val attempts = listOf(
            Pair(true, true),
            Pair(false, true),
            Pair(false, false),
        )
        var lastError: Exception? = null
        for ((includeLatencyKey, includeOperatingRate) in attempts) {
            val format = createBaseFormat(
                includeLatencyKey = includeLatencyKey,
                includeOperatingRate = includeOperatingRate,
            )
            try {
                mediaCodec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                return
            } catch (e: Exception) {
                lastError = e
                Log.w(
                    TAG,
                    "Encoder configure rejected (latency=$includeLatencyKey, opRate=$includeOperatingRate): ${e.message}",
                )
            }
        }
        throw lastError ?: IllegalStateException("MediaCodec configure failed")
    }

    private fun createBaseFormat(
        includeLatencyKey: Boolean,
        includeOperatingRate: Boolean,
    ): MediaFormat {
        return MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            if (includeOperatingRate && Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                setInteger(MediaFormat.KEY_OPERATING_RATE, maxOf(fps, 60))
            }
            if (includeLatencyKey && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                setInteger(MediaFormat.KEY_LATENCY, 0)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            }
        }
    }

    fun updateBitrate(newBitrateBps: Int): Boolean {
        synchronized(lock) {
            val c = codec ?: return false
            if (!started) return false
            return try {
                val params = Bundle().apply {
                    putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, newBitrateBps)
                }
                c.setParameters(params)
                bitrateBps = newBitrateBps
                Log.i(TAG, "Updated bitrate live to ${newBitrateBps / 1_000_000}Mbps")
                true
            } catch (e: Exception) {
                Log.w(TAG, "Dynamic bitrate update failed; will reconfigure encoder: ${e.message}")
                false
            }
        }
    }

    fun requestSyncFrame() {
        synchronized(lock) {
            val c = codec ?: return
            if (!started) return
            try {
                val params = Bundle().apply {
                    putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
                }
                c.setParameters(params)
            } catch (e: Exception) {
                Log.w(TAG, "requestSyncFrame ignored: ${e.message}")
            }
        }
    }

    fun stopAndRelease() {
        val c: MediaCodec?
        val s: Surface?
        val t: HandlerThread?
        synchronized(lock) {
            started = false
            c = codec
            codec = null
            s = if (::inputSurface.isInitialized) inputSurface else null
            t = encoderThread
            encoderThread = null
        }

        try {
            c?.stop()
        } catch (_: Exception) {
        }
        try {
            c?.release()
        } catch (_: Exception) {
        }
        try {
            s?.release()
        } catch (_: Exception) {
        }
        t?.quitSafely()
        Log.i(TAG, "Released H.264 encoder (${width}x${height})")
    }

    private fun createCallback() = object : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
            // Surface input mode: no input buffers to queue.
        }

        override fun onOutputBufferAvailable(
            codec: MediaCodec,
            index: Int,
            info: MediaCodec.BufferInfo,
        ) {
            if (!started) {
                try {
                    codec.releaseOutputBuffer(index, false)
                } catch (_: Exception) {
                }
                return
            }

            try {
                val buffer = codec.getOutputBuffer(index)
                val size = info.size
                if (buffer != null && size > 0 && size <= YoriProtocol.MAX_PAYLOAD_LEN) {
                    if (stagingBuffer.size < size) {
                        stagingBuffer = ByteArray(maxOf(size, stagingBuffer.size * 2))
                    }
                    buffer.position(info.offset)
                    buffer.limit(info.offset + size)
                    buffer.get(stagingBuffer, 0, size)

                    var flags = 0
                    if ((info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                        flags = flags or YoriProtocol.FLAG_CONFIG
                    }
                    if ((info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0) {
                        flags = flags or YoriProtocol.FLAG_KEYFRAME
                    }

                    onEncodedPacket(stagingBuffer, size, info.presentationTimeUs, flags)
                }
            } catch (e: Exception) {
                Log.w(TAG, "Error handling encoded buffer: ${e.message}")
            } finally {
                try {
                    codec.releaseOutputBuffer(index, false)
                } catch (_: Exception) {
                }
            }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            Log.e(TAG, "MediaCodec error: ${e.diagnosticInfo}", e)
            onEncoderError("エンコーダエラー: ${e.message ?: "CodecException"}")
        }

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {
            Log.i(TAG, "MediaCodec output format: $format")
        }
    }

    private companion object {
        const val TAG = "YoriH264Encoder"
    }
}
