package dev.yoricamera.app.protocol

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalSocketAuthTest {

    @Test
    fun allowsAdbdRootAndSelfOnly() {
        val selfUid = 10234
        assertTrue(LocalSocketAuth.isAllowedPeerUid(LocalSocketAuth.SHELL_UID, selfUid))
        assertTrue(LocalSocketAuth.isAllowedPeerUid(LocalSocketAuth.ROOT_UID, selfUid))
        assertTrue(LocalSocketAuth.isAllowedPeerUid(selfUid, selfUid))
    }

    @Test
    fun rejectsOtherAppsAndUnknownUids() {
        val selfUid = 10234
        assertFalse(LocalSocketAuth.isAllowedPeerUid(10235, selfUid))
        assertFalse(LocalSocketAuth.isAllowedPeerUid(10000, selfUid))
        assertFalse(LocalSocketAuth.isAllowedPeerUid(1000, selfUid))
        assertFalse(LocalSocketAuth.isAllowedPeerUid(-1, selfUid))
    }
}
