package dev.yoricamera.app.camera

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import dev.yoricamera.app.encoder.H264SurfaceEncoder
import dev.yoricamera.app.protocol.ControlProtocol
import dev.yoricamera.app.protocol.ControlSocketServer
import dev.yoricamera.app.protocol.VideoSocketServer
import dev.yoricamera.app.protocol.YoriProtocol
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.updateAndGet
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/**
 * Orchestrates Camera2 -> zero-copy MediaCodec H.264 -> LocalServerSocket("yoricamera_video")
 * on a dedicated serialized HandlerThread so lens/resolution/FPS/bitrate switches never race.
 */
class YoriCameraPipeline(context: Context) {
    private val appContext = context.applicationContext
    private val cameraManager = appContext.getSystemService(Context.CAMERA_SERVICE) as CameraManager
    private val settingsStore = CameraSettingsStore(appContext)

    private val cameraThread = HandlerThread("yoricamera-camera").apply { start() }
    private val cameraHandler = Handler(cameraThread.looper)
    private val cameraExecutor = Executor { runnable -> cameraHandler.post(runnable) }

    private val socketServer = VideoSocketServer(
        onClientConnected = {
            // Immediately emit an IDR sync frame after VideoSocketServer replays cached SPS/PPS.
            activeEncoder?.requestSyncFrame()
        },
    )

    private val _uiState = MutableStateFlow(CameraUiState())
    val uiState: StateFlow<CameraUiState> = _uiState.asStateFlow()

    private val controlServer = ControlSocketServer(
        getCurrentState = { _uiState.value },
        onCommand = { cmd -> handleControlCommand(cmd) },
    )

    private inline fun updateUiState(transform: (CameraUiState) -> CameraUiState) {
        val next = _uiState.updateAndGet(transform)
        controlServer.publishState(next)
    }

    private var previewTexture: SurfaceTexture? = null
    private var previewSurface: Surface? = null

    private var cameraDevice: CameraDevice? = null
    private var openCameraId: String? = null
    private var captureSession: CameraCaptureSession? = null
    @Volatile
    private var activeEncoder: H264SurfaceEncoder? = null

    private var isActive = false
    private var hasPermission = false
    private var generation = 0

    @Volatile
    private var displayRotationDeg: Int = 0
    @Volatile
    private var activeLens: LensOption? = null

    // Lightweight encoded FPS telemetry (updated once per second)
    private val fpsWindowFrames = AtomicInteger(0)
    private val fpsWindowStartMs = AtomicLong(0L)

    init {
        socketServer.start()
        controlServer.start()
        cameraHandler.post {
            discoverLensesLocked()
        }
    }

    val isClientConnected: StateFlow<Boolean>
        get() = socketServer.isClientConnected

    fun setCameraPermissionGranted(granted: Boolean) {
        cameraHandler.post {
            val changed = hasPermission != granted
            hasPermission = granted
            if (granted) {
                if (_uiState.value.availableLenses.isEmpty()) {
                    discoverLensesLocked()
                }
                if (isActive && (changed || cameraDevice == null)) {
                    reconfigurePipelineLocked(forceCameraReopen = false)
                }
            } else {
                teardownCameraAndEncoderLocked()
            }
        }
    }

    fun startStreaming() {
        cameraHandler.post {
            isActive = true
            if (hasPermission) {
                if (_uiState.value.availableLenses.isEmpty()) {
                    discoverLensesLocked()
                }
                reconfigurePipelineLocked(forceCameraReopen = false)
            }
        }
    }

    fun stopStreaming() {
        cameraHandler.post {
            isActive = false
            teardownCameraAndEncoderLocked()
        }
    }

    fun attachPreviewSurface(surfaceTexture: SurfaceTexture) {
        cameraHandler.post {
            val oldTexture = previewTexture
            if (oldTexture === surfaceTexture && previewSurface != null) return@post

            previewSurface?.release()
            previewTexture = surfaceTexture
            val res = _uiState.value.selectedResolution
            surfaceTexture.setDefaultBufferSize(res.width, res.height)
            previewSurface = Surface(surfaceTexture)

            if (isActive && hasPermission) {
                reconfigurePipelineLocked(forceCameraReopen = false)
            }
        }
    }

    fun detachPreviewSurface() {
        cameraHandler.post {
            teardownSessionAndEncoderLocked()
            previewSurface?.release()
            previewSurface = null
            previewTexture = null
        }
    }

    fun updateDisplayRotation(displayRotationDegrees: Int) {
        displayRotationDeg = ((displayRotationDegrees % 360) + 360) % 360
        activeLens?.let { lens ->
            socketServer.updateRotation(
                YoriProtocol.computeUprightRotation(
                    sensorOrientationDeg = lens.sensorOrientation,
                    displayRotationDeg = displayRotationDeg,
                    isFrontFacing = lens.isFrontFacing,
                ),
            )
        }
    }

    fun selectLens(lens: LensOption) {
        cameraHandler.post {
            val current = _uiState.value
            val prevLens = current.selectedLens
            if (prevLens == lens) return@post

            val nextRes = resolveResolutionForLens(lens, current.selectedResolution)
            val nextFps = resolveFpsForLens(lens, nextRes, current.selectedFps)

            val sameCameraIdAndStreamParams =
                prevLens != null &&
                    prevLens.cameraId == lens.cameraId &&
                    nextRes == current.selectedResolution &&
                    nextFps == current.selectedFps &&
                    captureSession != null &&
                    cameraDevice != null

            activeLens = lens
            updateUiState {
                it.copy(
                    selectedLens = lens,
                    selectedResolution = nextRes,
                    selectedFps = nextFps,
                    errorMessage = null,
                )
            }
            settingsStore.save(lens.type, nextRes, nextFps, current.selectedBitrate)
            updateRotationInSocketServer(lens)

            if (sameCameraIdAndStreamParams) {
                // Logical Back <-> Ultra-Wide zoom switch without dropping the H.264 stream!
                applyRepeatingRequestLocked(cameraDevice!!, captureSession!!, lens, nextFps)
                return@post
            }

            if (isActive && hasPermission) {
                val reuseEncoder = activeEncoder != null &&
                    activeEncoder?.width == nextRes.width &&
                    activeEncoder?.height == nextRes.height
                reconfigurePipelineLocked(
                    forceCameraReopen = prevLens?.cameraId != lens.cameraId,
                    reuseEncoderIfSameSize = reuseEncoder,
                )
            }
        }
    }

    fun selectResolution(resolution: ResolutionOption) {
        cameraHandler.post {
            val current = _uiState.value
            val lens = current.selectedLens ?: return@post
            if (resolution !in lens.supportedResolutions) return@post
            if (current.selectedResolution == resolution) return@post

            val nextFps = resolveFpsForLens(lens, resolution, current.selectedFps)
            updateUiState {
                it.copy(
                    selectedResolution = resolution,
                    selectedFps = nextFps,
                    errorMessage = null,
                )
            }
            settingsStore.save(lens.type, resolution, nextFps, current.selectedBitrate)
            if (isActive && hasPermission) {
                reconfigurePipelineLocked(forceCameraReopen = false, reuseEncoderIfSameSize = false)
            }
        }
    }

    fun selectFps(fps: Int) {
        cameraHandler.post {
            val current = _uiState.value
            val lens = current.selectedLens ?: return@post
            if (fps !in lens.supportedFpsFor(current.selectedResolution)) return@post
            if (current.selectedFps == fps) return@post

            updateUiState { it.copy(selectedFps = fps, errorMessage = null) }
            settingsStore.save(lens.type, current.selectedResolution, fps, current.selectedBitrate)

            val dev = cameraDevice
            val session = captureSession
            if (isActive && hasPermission && dev != null && session != null && activeEncoder != null) {
                // Live AE FPS range update — zero encoder teardown and zero black frame!
                applyRepeatingRequestLocked(dev, session, lens, fps)
            } else if (isActive && hasPermission) {
                reconfigurePipelineLocked(forceCameraReopen = false, reuseEncoderIfSameSize = false)
            }
        }
    }

    fun selectBitrate(bitrate: BitratePreset) {
        cameraHandler.post {
            val current = _uiState.value
            if (current.selectedBitrate == bitrate) return@post
            updateUiState { it.copy(selectedBitrate = bitrate, errorMessage = null) }
            settingsStore.save(current.selectedLens?.type, current.selectedResolution, current.selectedFps, bitrate)

            if (isActive && hasPermission) {
                val enc = activeEncoder
                if (enc != null && captureSession != null && enc.updateBitrate(bitrate.bps)) {
                    // Live dynamic bitrate update — zero interruption!
                    return@post
                }
                reconfigurePipelineLocked(forceCameraReopen = false, reuseEncoderIfSameSize = false)
            }
        }
    }

    fun release() {
        cameraHandler.post {
            isActive = false
            teardownCameraAndEncoderLocked()
            previewSurface?.release()
            previewSurface = null
            previewTexture = null
            controlServer.stop()
            socketServer.stop()
            cameraThread.quitSafely()
        }
    }

    private fun handleControlCommand(cmd: ControlProtocol.Command) {
        if (cmd !is ControlProtocol.Command.Set) return
        cmd.lens?.let { targetType ->
            cameraHandler.post {
                val match = _uiState.value.availableLenses.firstOrNull { it.type == targetType }
                if (match != null) selectLens(match)
            }
        }
        cmd.resolutionLabel?.let { label ->
            cameraHandler.post {
                val lens = _uiState.value.selectedLens ?: return@post
                val match = lens.supportedResolutions.firstOrNull {
                    it.label.equals(label, ignoreCase = true)
                }
                if (match != null) selectResolution(match)
            }
        }
        cmd.fps?.let { fps ->
            cameraHandler.post {
                selectFps(fps)
            }
        }
        cmd.bitrate?.let { bitrate ->
            cameraHandler.post {
                selectBitrate(bitrate)
            }
        }
    }

    private fun discoverLensesLocked() {
        val lenses = CameraLensCatalog.discover(cameraManager)
        val saved = settingsStore.load()

        val defaultLens = saved.lensType?.let { wanted -> lenses.firstOrNull { it.type == wanted } }
            ?: lenses.firstOrNull { it.type == LensType.BACK }
            ?: lenses.firstOrNull()

        val preferredRes = saved.resolutionLabel?.let { label ->
            defaultLens?.supportedResolutions?.firstOrNull { it.label == label }
        } ?: ResolutionOption.FHD_1080P

        val defaultRes = if (defaultLens != null) {
            resolveResolutionForLens(defaultLens, preferredRes)
        } else {
            ResolutionOption.HD_720P
        }
        val defaultFps = if (defaultLens != null) {
            resolveFpsForLens(defaultLens, defaultRes, saved.fps ?: 30)
        } else {
            30
        }
        val defaultBitrate = saved.bitrate ?: BitratePreset.MBPS_4

        activeLens = defaultLens
        if (defaultLens != null) {
            updateRotationInSocketServer(defaultLens)
        }

        updateUiState {
            it.copy(
                availableLenses = lenses,
                selectedLens = defaultLens,
                selectedResolution = defaultRes,
                selectedFps = defaultFps,
                selectedBitrate = defaultBitrate,
                errorMessage = if (lenses.isEmpty()) "利用可能なカメラが見つかりません" else null,
            )
        }
    }

    @SuppressLint("MissingPermission")
    private fun reconfigurePipelineLocked(
        forceCameraReopen: Boolean,
        reuseEncoderIfSameSize: Boolean = false,
    ) {
        if (!isActive || !hasPermission) return
        val lens = _uiState.value.selectedLens ?: return
        val texture = previewTexture ?: return

        generation += 1
        val currentGen = generation
        updateUiState { it.copy(isReconfiguring = true, errorMessage = null) }

        val res = _uiState.value.selectedResolution
        val canReuseEncoder = reuseEncoderIfSameSize &&
            activeEncoder != null &&
            activeEncoder?.width == res.width &&
            activeEncoder?.height == res.height

        if (canReuseEncoder) {
            teardownSessionOnlyLocked()
        } else {
            teardownSessionAndEncoderLocked()
        }

        // Ensure preview SurfaceTexture buffer size matches stream aspect ratio cleanly.
        texture.setDefaultBufferSize(res.width, res.height)
        if (previewSurface == null || previewSurface?.isValid != true) {
            previewSurface?.release()
            previewSurface = Surface(texture)
        }

        val existingDevice = cameraDevice
        if (!forceCameraReopen && existingDevice != null && openCameraId == lens.cameraId) {
            startEncoderAndSessionLocked(existingDevice, lens, currentGen, reuseExistingEncoder = canReuseEncoder)
            return
        }

        closeCameraDeviceLocked()

        try {
            cameraManager.openCamera(
                lens.cameraId,
                object : CameraDevice.StateCallback() {
                    override fun onOpened(camera: CameraDevice) {
                        if (!isActive || currentGen != generation) {
                            camera.close()
                            return
                        }
                        cameraDevice = camera
                        openCameraId = lens.cameraId
                        startEncoderAndSessionLocked(camera, lens, currentGen, reuseExistingEncoder = canReuseEncoder)
                    }

                    override fun onDisconnected(camera: CameraDevice) {
                        Log.w(TAG, "CameraDevice disconnected: ${camera.id}")
                        if (cameraDevice === camera) {
                            teardownCameraAndEncoderLocked()
                        } else {
                            camera.close()
                        }
                        updateUiState {
                            it.copy(isStreaming = false, isReconfiguring = false, actualFps = 0)
                        }
                    }

                    override fun onError(camera: CameraDevice, error: Int) {
                        Log.e(TAG, "CameraDevice error=$error on id=${camera.id}")
                        if (cameraDevice === camera) {
                            teardownCameraAndEncoderLocked()
                        } else {
                            camera.close()
                        }
                        updateUiState {
                            it.copy(
                                isStreaming = false,
                                isReconfiguring = false,
                                actualFps = 0,
                                errorMessage = "カメラを開けませんでした (code=$error)",
                            )
                        }
                    }
                },
                cameraHandler,
            )
        } catch (e: CameraAccessException) {
            Log.e(TAG, "openCamera failed", e)
            updateUiState {
                it.copy(
                    isStreaming = false,
                    isReconfiguring = false,
                    errorMessage = "カメラへのアクセスに失敗しました",
                )
            }
        } catch (e: SecurityException) {
            Log.e(TAG, "Camera permission missing", e)
            updateUiState {
                it.copy(isStreaming = false, isReconfiguring = false)
            }
        }
    }

    private fun startEncoderAndSessionLocked(
        device: CameraDevice,
        lens: LensOption,
        expectedGen: Int,
        reuseExistingEncoder: Boolean = false,
    ) {
        if (!isActive || expectedGen != generation) return
        val pSurface = previewSurface ?: return
        if (!pSurface.isValid) return

        val state = _uiState.value
        val res = state.selectedResolution
        val fps = state.selectedFps
        val bitrate = state.selectedBitrate

        val existing = activeEncoder
        val encoder: H264SurfaceEncoder
        val reusing = reuseExistingEncoder &&
            existing != null &&
            existing.width == res.width &&
            existing.height == res.height &&
            existing.inputSurface.isValid

        if (reusing) {
            encoder = existing
            if (encoder.bitrateBps != bitrate.bps) {
                encoder.updateBitrate(bitrate.bps)
            }
            Log.i(TAG, "Reusing active H.264 encoder (${res.width}x${res.height}) across lens switch")
        } else {
            socketServer.clearCachedConfig()
            fpsWindowFrames.set(0)
            fpsWindowStartMs.set(SystemClock.elapsedRealtime())

            val fresh = H264SurfaceEncoder(
                width = res.width,
                height = res.height,
                fps = fps,
                initialBitrateBps = bitrate.bps,
                onEncodedPacket = { data, length, ptsUs, flags ->
                    val currentLens = activeLens ?: lens
                    val rot = YoriProtocol.computeUprightRotation(
                        sensorOrientationDeg = currentLens.sensorOrientation,
                        displayRotationDeg = displayRotationDeg,
                        isFrontFacing = currentLens.isFrontFacing,
                    )
                    socketServer.sendEncodedPacket(data, length, ptsUs, flags, rot)

                    // Count non-config video frames for smooth tnum FPS telemetry
                    if ((flags and YoriProtocol.FLAG_CONFIG) == 0 || (flags and YoriProtocol.FLAG_KEYFRAME) != 0) {
                        recordEncodedFrame()
                    }
                },
                onEncoderError = { msg ->
                    cameraHandler.post {
                        updateUiState { it.copy(errorMessage = msg, isStreaming = false, isReconfiguring = false) }
                    }
                },
            )

            try {
                fresh.start()
            } catch (e: Exception) {
                Log.e(TAG, "Failed to start H264SurfaceEncoder", e)
                fresh.stopAndRelease()
                updateUiState {
                    it.copy(
                        isStreaming = false,
                        isReconfiguring = false,
                        errorMessage = "H.264 エンコーダの初期化に失敗しました (${res.label} ${fps}fps)",
                    )
                }
                return
            }

            activeEncoder = fresh
            encoder = fresh
        }

        val targets = listOf(pSurface, encoder.inputSurface)

        val sessionCallback = object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(session: CameraCaptureSession) {
                if (!isActive || expectedGen != generation || cameraDevice !== device) {
                    try {
                        session.close()
                    } catch (_: Exception) {
                    }
                    return
                }
                captureSession = session
                applyRepeatingRequestLocked(device, session, lens, fps)
                updateUiState {
                    it.copy(isStreaming = true, isReconfiguring = false, errorMessage = null)
                }
                // Request an immediate sync frame so the PC client snaps cleanly to the new lens/config.
                encoder.requestSyncFrame()
            }

            override fun onConfigureFailed(session: CameraCaptureSession) {
                Log.e(TAG, "CameraCaptureSession configure failed for ${res.width}x${res.height}@${fps} (reusing=$reusing)")
                if (expectedGen == generation) {
                    if (reusing) {
                        // Some vendor HALs reject reusing an inputSurface across two different CameraDevices.
                        // Automatically fall back to recreating the encoder cleanly.
                        teardownSessionAndEncoderLocked()
                        startEncoderAndSessionLocked(device, lens, expectedGen, reuseExistingEncoder = false)
                        return
                    }
                    teardownSessionAndEncoderLocked()
                    updateUiState {
                        it.copy(
                            isStreaming = false,
                            isReconfiguring = false,
                            errorMessage = "カメラセッション構成に失敗しました (${res.label} ${fps}fps)",
                        )
                    }
                }
            }
        }

        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val outputs = targets.map { OutputConfiguration(it) }
                val config = SessionConfiguration(
                    SessionConfiguration.SESSION_REGULAR,
                    outputs,
                    cameraExecutor,
                    sessionCallback,
                )
                device.createCaptureSession(config)
            } else {
                @Suppress("DEPRECATION")
                device.createCaptureSession(targets, sessionCallback, cameraHandler)
            }
        } catch (e: Exception) {
            Log.e(TAG, "createCaptureSession threw exception", e)
            teardownSessionAndEncoderLocked()
            updateUiState {
                it.copy(
                    isStreaming = false,
                    isReconfiguring = false,
                    errorMessage = "カメラセッション開始に失敗しました",
                )
            }
        }
    }

    private fun applyRepeatingRequestLocked(
        device: CameraDevice,
        session: CameraCaptureSession,
        lens: LensOption,
        fps: Int,
    ) {
        val pSurface = previewSurface ?: return
        val encSurface = activeEncoder?.inputSurface ?: return
        if (!pSurface.isValid || !encSurface.isValid) return

        try {
            val builder = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                addTarget(pSurface)
                addTarget(encSurface)
                set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
                set(CaptureRequest.CONTROL_AE_MODE, CaptureRequest.CONTROL_AE_MODE_ON)
                set(
                    CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE,
                    CameraLensCatalog.selectBestFpsRange(lens.fpsRanges, fps),
                )
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    set(CaptureRequest.CONTROL_ZOOM_RATIO, lens.wideZoomRatio ?: 1.0f)
                }
            }
            session.setRepeatingRequest(builder.build(), null, cameraHandler)
        } catch (e: Exception) {
            Log.e(TAG, "setRepeatingRequest failed", e)
            updateUiState { it.copy(errorMessage = "プレビュー・配信の開始に失敗しました") }
        }
    }

    private fun teardownSessionOnlyLocked() {
        val session = captureSession
        captureSession = null
        if (session != null) {
            try {
                session.stopRepeating()
            } catch (_: Exception) {
            }
            try {
                session.close()
            } catch (_: Exception) {
            }
        }
    }

    private fun teardownSessionAndEncoderLocked() {
        teardownSessionOnlyLocked()

        val enc = activeEncoder
        activeEncoder = null
        enc?.stopAndRelease()
        updateUiState { it.copy(isStreaming = false, actualFps = 0) }
    }

    private fun closeCameraDeviceLocked() {
        val dev = cameraDevice
        cameraDevice = null
        openCameraId = null
        if (dev != null) {
            try {
                dev.close()
            } catch (_: Exception) {
            }
        }
    }

    private fun teardownCameraAndEncoderLocked() {
        generation += 1
        teardownSessionAndEncoderLocked()
        closeCameraDeviceLocked()
        updateUiState { it.copy(isReconfiguring = false) }
    }

    private fun updateRotationInSocketServer(lens: LensOption) {
        socketServer.updateRotation(
            YoriProtocol.computeUprightRotation(
                sensorOrientationDeg = lens.sensorOrientation,
                displayRotationDeg = displayRotationDeg,
                isFrontFacing = lens.isFrontFacing,
            ),
        )
    }

    private fun recordEncodedFrame() {
        val count = fpsWindowFrames.incrementAndGet()
        val now = SystemClock.elapsedRealtime()
        val start = fpsWindowStartMs.get()
        if (start == 0L) {
            fpsWindowStartMs.compareAndSet(0L, now)
            return
        }
        val elapsedMs = now - start
        if (elapsedMs >= 1000L && fpsWindowStartMs.compareAndSet(start, now)) {
            fpsWindowFrames.addAndGet(-count)
            val measured = ((count * 1000L) / elapsedMs).toInt().coerceAtLeast(0)
            updateUiState { if (it.actualFps == measured) it else it.copy(actualFps = measured) }
        }
    }

    private fun resolveResolutionForLens(
        lens: LensOption,
        preferred: ResolutionOption,
    ): ResolutionOption {
        return if (preferred in lens.supportedResolutions) {
            preferred
        } else {
            lens.supportedResolutions.lastOrNull() ?: ResolutionOption.HD_720P
        }
    }

    private fun resolveFpsForLens(
        lens: LensOption,
        resolution: ResolutionOption,
        preferredFps: Int,
    ): Int {
        val supported = lens.supportedFpsFor(resolution)
        return if (preferredFps in supported) preferredFps else (supported.firstOrNull() ?: 30)
    }

    private companion object {
        const val TAG = "YoriCameraPipeline"
    }
}
