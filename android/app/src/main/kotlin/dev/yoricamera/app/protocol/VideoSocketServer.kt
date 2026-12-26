package dev.yoricamera.app.protocol

import android.net.LocalServerSocket
import android.net.LocalSocket
import android.net.LocalSocketAddress
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.IOException
import java.io.OutputStream
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Manages `LocalServerSocket("yoricamera_video")` for USB ADB streaming (no INTERNET permission).
 *
 * Enforces docs/protocol.md §1.2 & §3.1:
 * - At most 1 active client connection at a time (new client closes previous stale socket).
 * - Caches latest SPS/PPS codec config and immediately replays it on new client connect.
 * - Invokes [onClientConnected] so the encoder immediately emits an IDR sync frame.
 * - Survives client disconnects (IOException / Broken pipe) without stopping the encoder.
 */
class VideoSocketServer(
    private val onClientConnected: () -> Unit,
) {
    private val running = AtomicBoolean(false)
    private val writeLock = Any()
    private val headerBuf = ByteArray(YoriProtocol.HEADER_LEN)

    private var serverSocket: LocalServerSocket? = null
    private var acceptThread: Thread? = null

    private var activeClient: LocalSocket? = null
    private var activeOutput: OutputStream? = null

    private var cachedConfig: ByteArray? = null
    @Volatile
    private var latestRotation: YoriProtocol.RotationCode = YoriProtocol.RotationCode.DEG_0

    private val _isClientConnected = MutableStateFlow(false)
    val isClientConnected: StateFlow<Boolean> = _isClientConnected.asStateFlow()

    fun start() {
        if (!running.compareAndSet(false, true)) return

        try {
            val server = LocalServerSocket(YoriProtocol.SOCKET_NAME)
            serverSocket = server

            val thread = Thread({ acceptLoop(server) }, "yoricamera-accept").apply {
                isDaemon = true
                start()
            }
            acceptThread = thread
            Log.i(TAG, "Listening on localabstract:${YoriProtocol.SOCKET_NAME}")
        } catch (e: IOException) {
            running.set(false)
            Log.e(TAG, "Failed to bind LocalServerSocket(${YoriProtocol.SOCKET_NAME})", e)
        }
    }

    fun stop() {
        if (!running.compareAndSet(true, false)) return

        synchronized(writeLock) {
            closeActiveClientLocked()
        }

        val server = serverSocket
        serverSocket = null
        try {
            server?.close()
        } catch (_: IOException) {
        }

        // Unblock accept() on Linux/Android kernels where closing LocalServerSocket alone may block.
        try {
            LocalSocket().use { wake ->
                wake.connect(LocalSocketAddress(YoriProtocol.SOCKET_NAME, LocalSocketAddress.Namespace.ABSTRACT))
            }
        } catch (_: IOException) {
        }

        acceptThread?.interrupt()
        acceptThread = null
        Log.i(TAG, "Stopped LocalServerSocket(${YoriProtocol.SOCKET_NAME})")
    }

    fun clearCachedConfig() {
        synchronized(writeLock) {
            cachedConfig = null
        }
    }

    fun updateRotation(rotation: YoriProtocol.RotationCode) {
        latestRotation = rotation
    }

    /**
     * Caches codec configuration if present and writes one framed packet to the active PC client.
     * Safe to invoke from the MediaCodec output callback thread.
     */
    fun sendEncodedPacket(
        payload: ByteArray,
        length: Int,
        ptsUs: Long,
        flags: Int,
        rotation: YoriProtocol.RotationCode,
    ) {
        if (length !in YoriProtocol.MIN_PAYLOAD_LEN..YoriProtocol.MAX_PAYLOAD_LEN) return

        latestRotation = rotation
        val isConfig = (flags and YoriProtocol.FLAG_CONFIG) != 0
        val isKeyframe = (flags and YoriProtocol.FLAG_KEYFRAME) != 0

        synchronized(writeLock) {
            if (isConfig) {
                val toCache = if (isKeyframe) {
                    YoriProtocol.extractParameterSets(payload, 0, length) ?: payload.copyOf(length)
                } else {
                    payload.copyOf(length)
                }
                cachedConfig = toCache
            }

            if (activeOutput != null) {
                writePacketLocked(payload, length, ptsUs, flags, rotation)
            }
        }
    }

    private fun acceptLoop(server: LocalServerSocket) {
        while (running.get()) {
            val client = try {
                server.accept()
            } catch (e: IOException) {
                if (running.get()) {
                    Log.w(TAG, "LocalServerSocket.accept() failed", e)
                }
                break
            }

            if (!running.get()) {
                try {
                    client.close()
                } catch (_: IOException) {
                }
                break
            }

            if (!LocalSocketAuth.isAuthorizedClient(client)) {
                val peerUid = LocalSocketAuth.getPeerUidOrNull(client)
                Log.w(TAG, "Rejected unauthorized client on localabstract:${YoriProtocol.SOCKET_NAME} (uid=$peerUid)")
                try {
                    client.close()
                } catch (_: IOException) {
                }
                continue
            }

            Log.i(TAG, "PC client connected on localabstract:${YoriProtocol.SOCKET_NAME}")
            var attached = false
            synchronized(writeLock) {
                closeActiveClientLocked()
                try {
                    client.sendBufferSize = SEND_BUFFER_BYTES
                    activeClient = client
                    activeOutput = client.outputStream
                    _isClientConnected.value = true
                    attached = true

                    // Mandatory handshake per docs/protocol.md §3.1:
                    // Send cached SPS/PPS CONFIG packet first, then request an immediate IDR keyframe.
                    val cfg = cachedConfig
                    if (cfg != null && cfg.isNotEmpty()) {
                        writePacketLocked(
                            payload = cfg,
                            length = cfg.size,
                            ptsUs = 0L,
                            flags = YoriProtocol.FLAG_CONFIG,
                            rotation = latestRotation,
                        )
                    }
                } catch (e: IOException) {
                    Log.w(TAG, "Failed to initialize accepted client socket", e)
                    closeActiveClientLocked()
                    attached = false
                }
            }

            if (attached) {
                onClientConnected()
            }
        }
    }

    private fun writePacketLocked(
        payload: ByteArray,
        length: Int,
        ptsUs: Long,
        flags: Int,
        rotation: YoriProtocol.RotationCode,
    ) {
        val out = activeOutput ?: return
        try {
            YoriProtocol.writeHeader(
                out = headerBuf,
                payloadLen = length,
                ptsUs = ptsUs,
                flags = flags,
                rotation = rotation,
            )
            out.write(headerBuf, 0, YoriProtocol.HEADER_LEN)
            out.write(payload, 0, length)
            out.flush()
        } catch (e: IOException) {
            Log.i(TAG, "PC client disconnected (${e.message ?: "IOException"}); keeping encoder alive")
            closeActiveClientLocked()
        }
    }

    private fun closeActiveClientLocked() {
        val client = activeClient
        activeClient = null
        activeOutput = null
        _isClientConnected.value = false
        if (client != null) {
            try {
                client.close()
            } catch (_: IOException) {
            }
        }
    }

    private companion object {
        const val TAG = "YoriSocketServer"
        const val SEND_BUFFER_BYTES = 512 * 1024
    }
}
