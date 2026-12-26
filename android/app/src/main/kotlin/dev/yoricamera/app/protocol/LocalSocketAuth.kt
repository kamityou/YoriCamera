package dev.yoricamera.app.protocol

import android.net.LocalSocket
import android.os.Process
import java.io.IOException

/**
 * Restricts abstract-namespace [android.net.LocalServerSocket] clients to trusted local peers:
 * - `adbd` (UID 2000 / [Process.SHELL_UID]) for USB ADB port forwarding
 * - `root` (UID 0) for rooted / `adb root` debugging
 * - Self ([Process.myUid]) for local shutdown wake-up connections
 *
 * Rejects arbitrary third-party apps on the same device (e.g. UID >= 10000) that lack CAMERA permission.
 */
internal object LocalSocketAuth {
    const val ROOT_UID = 0
    const val SHELL_UID = 2000

    fun isAllowedPeerUid(peerUid: Int, selfUid: Int): Boolean {
        return peerUid == ROOT_UID || peerUid == SHELL_UID || peerUid == selfUid
    }

    fun getPeerUidOrNull(client: LocalSocket): Int? {
        return try {
            client.peerCredentials.uid
        } catch (_: IOException) {
            null
        } catch (_: SecurityException) {
            null
        }
    }

    fun isAuthorizedClient(client: LocalSocket, selfUid: Int = Process.myUid()): Boolean {
        val peerUid = getPeerUidOrNull(client) ?: return false
        return isAllowedPeerUid(peerUid, selfUid)
    }
}
