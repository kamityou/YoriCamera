package dev.yoricamera.app.ui

import android.app.Application
import android.graphics.SurfaceTexture
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.yoricamera.app.camera.BitratePreset
import dev.yoricamera.app.camera.CameraUiState
import dev.yoricamera.app.camera.LensOption
import dev.yoricamera.app.camera.ResolutionOption
import dev.yoricamera.app.camera.YoriCameraPipeline
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update

class YoriCameraViewModel(application: Application) : AndroidViewModel(application) {
    private val pipeline = YoriCameraPipeline(application)

    val uiState: StateFlow<CameraUiState> = combine(
        pipeline.uiState,
        pipeline.isClientConnected,
    ) { state, connected ->
        state.copy(isPcConnected = connected)
    }.stateIn(
        scope = viewModelScope,
        started = SharingStarted.WhileSubscribed(5_000),
        initialValue = CameraUiState(),
    )

    private val _isImmersive = MutableStateFlow(false)
    val isImmersive: StateFlow<Boolean> = _isImmersive.asStateFlow()

    fun onPermissionResult(granted: Boolean) {
        pipeline.setCameraPermissionGranted(granted)
    }

    fun onAppStarted() {
        pipeline.startStreaming()
    }

    fun onAppStopped() {
        pipeline.stopStreaming()
    }

    fun onPreviewSurfaceReady(surfaceTexture: SurfaceTexture) {
        pipeline.attachPreviewSurface(surfaceTexture)
    }

    fun onPreviewSurfaceDestroyed() {
        pipeline.detachPreviewSurface()
    }

    fun onDisplayRotationChanged(displayRotationDegrees: Int) {
        pipeline.updateDisplayRotation(displayRotationDegrees)
    }

    fun selectLens(lens: LensOption) {
        pipeline.selectLens(lens)
    }

    fun selectResolution(resolution: ResolutionOption) {
        pipeline.selectResolution(resolution)
    }

    fun selectFps(fps: Int) {
        pipeline.selectFps(fps)
    }

    fun selectBitrate(bitrate: BitratePreset) {
        pipeline.selectBitrate(bitrate)
    }

    fun toggleImmersive() {
        _isImmersive.update { !it }
    }

    override fun onCleared() {
        pipeline.release()
        super.onCleared()
    }
}
