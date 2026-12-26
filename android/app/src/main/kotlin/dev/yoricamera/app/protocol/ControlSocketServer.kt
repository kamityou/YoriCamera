package dev.yoricamera.app.protocol

import android.net.LocalServerSocket
import android.net.LocalSocket
import android.net.LocalSocketAddress
import android.util.Log
import dev.yoricamera.app.camera.CameraUiState
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.io.OutputStream
import java.nio.charset.StandardCharsets
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Bidirectional NDJSON control server on `LocalServerSocket("yoricamera_ctrl")` (no INTERNET permission).
 * Single Source of Truth: docs/protocol.md §4.
 */
class ControlSocketServer(
    private val getCurrentState: () -> CameraUiState,
    private val onCommand: (ControlProtocol.Command) -> Unit,
) {
    private val running = AtomicBoolean(false)
    private val writeLock = Any()

    private var serverSocket: LocalServerSocket? = null
    private var acceptThread: Thread? = null

    private var activeClient: LocalSocket? = null
    private var activeOutput: OutputStream? = null
    private var lastSentJson: String? = null

    fun start() {
        if (!running.compareAndSet(false, true)) return
        try {
            val server = LocalServerSocket(ControlProtocol.CTRL_SOCKET_NAME)
            serverSocket = server
            acceptThread = Thread({ acceptLoop(server) }, "yoricamera-ctrl-accept").apply {
                isDaemon = true
                start()
            }
            Log.i(TAG, "Listening on localabstract:${ControlProtocol.CTRL_SOCKET_NAME}")
        } catch (e: IOException) {
            running.set(false)
            Log.e(TAG, "Failed to bind LocalServerSocket(${ControlProtocol.CTRL_SOCKET_NAME})", e)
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

        try {
            LocalSocket().use { wake ->
                wake.connect(
                    LocalSocketAddress(
                        ControlProtocol.CTRL_SOCKET_NAME,
                        LocalSocketAddress.Namespace.ABSTRACT,
                    ),
                )
            }
        } catch (_: IOException) {
        }

        acceptThread?.interrupt()
        acceptThread = null
        Log.i(TAG, "Stopped LocalServerSocket(${ControlProtocol.CTRL_SOCKET_NAME})")
    }

    fun publishState(state: CameraUiState, force: Boolean = false) {
        val json = ControlProtocol.encodeStateJson(state)
        synchronized(writeLock) {
            if (activeOutput == null) return
            if (!force && json == lastSentJson) return
            if (writeLineLocked(json)) {
                lastSentJson = json
            }
        }
    }

    private fun acceptLoop(server: LocalServerSocket) {
        while (running.get()) {
            val client = try {
                server.accept()
            } catch (e: IOException) {
                if (running.get()) {
                    Log.w(TAG, "Control accept() failed", e)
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
                Log.w(TAG, "Rejected unauthorized control client on localabstract:${ControlProtocol.CTRL_SOCKET_NAME} (uid=$peerUid)")
                try {
                    client.close()
                } catch (_: IOException) {
                }
                continue
            }

            Log.i(TAG, "Control client connected on localabstract:${ControlProtocol.CTRL_SOCKET_NAME}")
            synchronized(writeLock) {
                closeActiveClientLocked()
                try {
                    activeClient = client
                    activeOutput = client.outputStream
                    lastSentJson = null
                    val initialJson = ControlProtocol.encodeStateJson(getCurrentState())
                    if (writeLineLocked(initialJson)) {
                        lastSentJson = initialJson
                    }
                } catch (e: IOException) {
                    Log.w(TAG, "Failed to initialize control client", e)
                    closeActiveClientLocked()
                    continue
                }
            }

            // Spawn reader for this client so acceptLoop can immediately replace stale clients.
            Thread({ readClientLoop(client) }, "yoricamera-ctrl-rx").apply {
                isDaemon = true
                start()
            }
        }
    }

    private fun readClientLoop(client: LocalSocket) {
        try {
            val reader = BufferedReader(InputStreamReader(client.inputStream, StandardCharsets.UTF_8))
            while (running.get()) {
                val line = reader.readLine() ?: break
                if (line.length > ControlProtocol.MAX_LINE_BYTES) {
                    sendError(client, "line too long")
                    break
                }
                if (line.isBlank()) continue
                val cmd = ControlProtocol.parseCommand(line)
                if (cmd == null) {
                    sendError(client, "invalid command")
                } else {
                    when (cmd) {
                        ControlProtocol.Command.GetState -> publishState(getCurrentState(), force = true)
                        is ControlProtocol.Command.Set -> onCommand(cmd)
                    }
                }
            }
        } catch (_: IOException) {
        } finally {
            synchronized(writeLock) {
                if (activeClient === client) {
                    closeActiveClientLocked()
                } else {
                    try {
                        client.close()
                    } catch (_: IOException) {
                    }
                }
            }
        }
    }

    private fun sendError(client: LocalSocket, msg: String) {
        synchronized(writeLock) {
            if (activeClient === client) {
                writeLineLocked(ControlProtocol.encodeErrorJson(msg))
            }
        }
    }

    private fun writeLineLocked(json: String): Boolean {
        val out = activeOutput ?: return false
        return try {
            val bytes = (json + "\n").toByteArray(StandardCharsets.UTF_8)
            out.write(bytes)
            out.flush()
            true
        } catch (e: IOException) {
            Log.i(TAG, "Control client disconnected (${e.message ?: "IOException"})")
            closeActiveClientLocked()
            false
        }
    }

    private fun closeActiveClientLocked() {
        val c = activeClient
        activeClient = null
        activeOutput = null
        lastSentJson = null
        if (c != null) {
            try {
                c.close()
            } catch (_: IOException) {
            }
        }
    }

    private companion object {
        const val TAG = "YoriCtrlServer"
    }
}
