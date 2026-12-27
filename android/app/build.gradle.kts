import java.io.File
import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
  alias(libs.plugins.android.application)
  alias(libs.plugins.compose.compiler)
}

val localProps = Properties().apply {
  val propsFile = rootProject.file("local.properties")
  if (propsFile.isFile) {
    propsFile.inputStream().use { load(it) }
  }
}

fun resolveSigningValue(envName: String, propName: String): String? {
  return System.getenv(envName)?.trim()?.takeIf { it.isNotEmpty() }
    ?: localProps.getProperty(propName)?.trim()?.takeIf { it.isNotEmpty() }
}

fun resolveKeystoreFile(rawPath: String?): File {
  val home = System.getProperty("user.home")
  val path = rawPath ?: "$home/yoricamera-release.jks"
  return if (path.startsWith("~/")) {
    File(home, path.removePrefix("~/"))
  } else {
    File(path)
  }
}

val releaseStoreFile = resolveKeystoreFile(
  resolveSigningValue("YORICAMERA_KEYSTORE_PATH", "yoricamera.storeFile"),
)
val releaseStorePassword = resolveSigningValue("YORICAMERA_KEYSTORE_PASSWORD", "yoricamera.storePassword")
val releaseKeyAlias = resolveSigningValue("YORICAMERA_KEY_ALIAS", "yoricamera.keyAlias")
val releaseKeyPassword = resolveSigningValue("YORICAMERA_KEY_PASSWORD", "yoricamera.keyPassword")
  ?: releaseStorePassword
val hasReleaseSigning = releaseStoreFile.isFile &&
  !releaseStorePassword.isNullOrEmpty() &&
  !releaseKeyAlias.isNullOrEmpty() &&
  !releaseKeyPassword.isNullOrEmpty()

android {
  namespace = "dev.yoricamera.app"
  compileSdk = 36

  defaultConfig {
    applicationId = "dev.yoricamera.app"
    minSdk = 24
    targetSdk = 36
    versionCode = 6
    versionName = "0.2.4"
    testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
  }

  signingConfigs {
    if (hasReleaseSigning) {
      create("release") {
        storeFile = releaseStoreFile
        storePassword = releaseStorePassword
        keyAlias = releaseKeyAlias
        keyPassword = releaseKeyPassword
      }
    }
  }

  buildTypes {
    release {
      isMinifyEnabled = false
      if (hasReleaseSigning) {
        signingConfig = signingConfigs.getByName("release")
      }
      proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
    }
  }

  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }

  buildFeatures {
    compose = true
    aidl = false
    buildConfig = false
    shaders = false
  }

  packaging {
    resources {
      excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
  }
}

kotlin {
  compilerOptions {
    jvmTarget.set(JvmTarget.JVM_17)
  }
}

class RequireReleaseSigningAction(
  private val configured: Boolean,
) : org.gradle.api.Action<org.gradle.api.Task> {
  override fun execute(task: org.gradle.api.Task) {
    if (!configured) {
      throw org.gradle.api.GradleException(
        "Release signing is not configured. Set YORICAMERA_KEYSTORE_PATH / YORICAMERA_KEYSTORE_PASSWORD / " +
          "YORICAMERA_KEY_ALIAS (/ YORICAMERA_KEY_PASSWORD) or add yoricamera.storeFile, yoricamera.storePassword, " +
          "yoricamera.keyAlias (, yoricamera.keyPassword) to android/local.properties.",
      )
    }
  }
}

val releaseSigningAction = RequireReleaseSigningAction(hasReleaseSigning)

tasks.matching { it.name == "assembleRelease" || it.name == "bundleRelease" }.configureEach {
  doFirst(releaseSigningAction)
}

dependencies {
  val composeBom = platform(libs.androidx.compose.bom)
  implementation(composeBom)
  androidTestImplementation(composeBom)

  implementation(libs.androidx.core.ktx)
  implementation(libs.androidx.lifecycle.runtime.ktx)
  implementation(libs.androidx.lifecycle.runtime.compose)
  implementation(libs.androidx.lifecycle.viewmodel.compose)
  implementation(libs.androidx.activity.compose)

  implementation(libs.androidx.compose.ui)
  implementation(libs.androidx.compose.ui.tooling.preview)
  implementation(libs.androidx.compose.material3)

  debugImplementation(libs.androidx.compose.ui.tooling)
  debugImplementation(libs.androidx.compose.ui.test.manifest)

  testImplementation(libs.junit)
  testImplementation(libs.kotlinx.coroutines.test)

  androidTestImplementation(libs.androidx.compose.ui.test.junit4)
  androidTestImplementation(libs.androidx.test.core)
  androidTestImplementation(libs.androidx.test.ext.junit)
  androidTestImplementation(libs.androidx.test.runner)
  androidTestImplementation(libs.androidx.test.espresso.core)
}
