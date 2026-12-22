package dev.yoricamera.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Surface
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.yoricamera.app.ui.YoriCameraScreen
import dev.yoricamera.app.ui.YoriCameraViewModel
import dev.yoricamera.app.ui.theme.YoriCameraTheme

class MainActivity : ComponentActivity() {
    private val viewModel: YoriCameraViewModel by viewModels()

    private var hasCameraPermission by mutableStateOf(false)
    private var canRequestPermissionAgain by mutableStateOf(true)
    private var displaySurfaceRotation by mutableIntStateOf(Surface.ROTATION_0)

    private lateinit var displayManager: DisplayManager
    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            refreshDisplayRotation()
        }
    }

    private val cameraPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        hasCameraPermission = granted
        canRequestPermissionAgain = granted ||
            ActivityCompat.shouldShowRequestPermissionRationale(this, Manifest.permission.CAMERA)
        viewModel.onPermissionResult(granted)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        super.onCreate(savedInstanceState)

        // Keep screen awake during live preview / webcam streaming (SPEC §4.1)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        displayManager = getSystemService(Context.DISPLAY_SERVICE) as DisplayManager
        displayManager.registerDisplayListener(displayListener, Handler(Looper.getMainLooper()))
        refreshDisplayRotation()

        hasCameraPermission = isCameraPermissionGranted()
        viewModel.onPermissionResult(hasCameraPermission)
        if (!hasCameraPermission) {
            cameraPermissionLauncher.launch(Manifest.permission.CAMERA)
        }

        setContent {
            YoriCameraTheme {
                val uiState by viewModel.uiState.collectAsStateWithLifecycle()
                val isImmersive by viewModel.isImmersive.collectAsStateWithLifecycle()

                LaunchedEffect(isImmersive) {
                    applySystemBarsVisibility(immersive = isImmersive)
                }

                YoriCameraScreen(
                    uiState = uiState,
                    isImmersive = isImmersive,
                    hasCameraPermission = hasCameraPermission,
                    displaySurfaceRotation = displaySurfaceRotation,
                    onRequestPermission = {
                        cameraPermissionLauncher.launch(Manifest.permission.CAMERA)
                    },
                    onOpenSettings = {
                        val intent = Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", packageName, null),
                        )
                        startActivity(intent)
                    },
                    canRequestPermissionAgain = canRequestPermissionAgain,
                    onSurfaceAvailable = viewModel::onPreviewSurfaceReady,
                    onSurfaceDestroyed = viewModel::onPreviewSurfaceDestroyed,
                    onToggleImmersive = viewModel::toggleImmersive,
                    onSelectLens = viewModel::selectLens,
                    onSelectResolution = viewModel::selectResolution,
                    onSelectFps = viewModel::selectFps,
                    onSelectBitrate = viewModel::selectBitrate,
                )
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        refreshDisplayRotation()
    }

    override fun onStart() {
        super.onStart()
        refreshDisplayRotation()
        val granted = isCameraPermissionGranted()
        hasCameraPermission = granted
        viewModel.onPermissionResult(granted)
        viewModel.onAppStarted()
    }

    override fun onStop() {
        viewModel.onAppStopped()
        super.onStop()
    }

    override fun onDestroy() {
        if (::displayManager.isInitialized) {
            displayManager.unregisterDisplayListener(displayListener)
        }
        super.onDestroy()
    }

    private fun isCameraPermissionGranted(): Boolean {
        return ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.CAMERA,
        ) == PackageManager.PERMISSION_GRANTED
    }

    private fun refreshDisplayRotation() {
        val rotation = currentSurfaceRotation()
        displaySurfaceRotation = rotation
        viewModel.onDisplayRotationChanged(surfaceRotationToDegrees(rotation))
    }

    private fun currentSurfaceRotation(): Int {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            display?.rotation ?: Surface.ROTATION_0
        } else {
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay?.rotation ?: Surface.ROTATION_0
        }
    }

    private fun surfaceRotationToDegrees(surfaceRotation: Int): Int {
        return when (surfaceRotation) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
    }

    private fun applySystemBarsVisibility(immersive: Boolean) {
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (immersive) {
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
    }
}
