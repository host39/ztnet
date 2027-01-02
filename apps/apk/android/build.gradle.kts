import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
  alias(libs.plugins.android.application)
  alias(libs.plugins.android.library) apply false
  alias(libs.plugins.kotlin.serialization)
  alias(libs.plugins.kotlin.compose)
  alias(libs.plugins.ktfmt)
}

repositories {
  google()
  mavenCentral()
}

kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17 } }

val ztnetVariants = listOf("plain", "headquarter", "full")
val palladiumUi = findProject(":palladium-firewall-ui")
val headquarterAgent = findProject(":headquarter-agent")
val agentVariants = if (headquarterAgent == null) emptySet() else setOf("headquarter", "full")
val headquarterAbis = listOf("armeabi-v7a", "arm64-v8a", "x86_64")

android {
  ndkVersion = "23.1.7779620"
  compileSdk = providers.gradleProperty("androidCompileSdk").get().toInt()

  defaultConfig {
    applicationId = "io.github.host39.ztnet"
    minSdk = 26
    targetSdk = providers.gradleProperty("androidApiLevel").get().toInt()

    versionCode = computeVersionCode()
    versionName = getVersionProperty("VERSION_LONG")
    testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

    buildConfigField(
        "boolean",
        "USE_GOOGLE_DNS_FALLBACK",
        getLocalProperty("tailscale.useGoogleDnsFallback", "true"),
    )
  }

  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }

  lint { warningsAsErrors = true }

  buildFeatures {
    buildConfig = true
    compose = true
  }

  flavorDimensions += "version"
  productFlavors {
    for (variant in ztnetVariants) {
      create(variant) {
        dimension = "version"
        if (variant in agentVariants) {
          minSdk = 31
          ndk { abiFilters += headquarterAbis }
        } else if (variant == "full") {
          minSdk = 29
        }
        buildConfigField("boolean", "HAS_FIREWALL", (variant == "full").toString())
        manifestPlaceholders["ztnetControlProvider"] =
            if (variant == "full") "io.github.host39.ztnet.FirewallProvider"
            else "io.github.host39.ztnet.NetworkProvider"
        manifestPlaceholders["ztnetName"] =
            when (variant) {
              "headquarter" -> "ZTNET With Headquarter"
              "full" -> "ZTNET Full"
              else -> "@string/app_name"
            }
      }
    }
  }
  for (variant in ztnetVariants) {
    sourceSets.getByName(variant) {
      if (variant != "full") kotlin.directories.add("src/networkOnly/java")
      if (variant in agentVariants) {
        kotlin.directories.add("src/withHeadquarter/java")
        manifest.srcFile("src/withHeadquarter/AndroidManifest.xml")
      } else {
        kotlin.directories.add("src/noHeadquarter/java")
      }
    }
  }
  namespace = "com.tailscale.ipn"

  buildTypes {
    debug { manifestPlaceholders["leanbackRequired"] = isTV() }

    release {
      manifestPlaceholders["leanbackRequired"] = isTV()
      isMinifyEnabled = true
      isShrinkResources = true

      proguardFiles(
          getDefaultProguardFile("proguard-android-optimize.txt"),
          "proguard-rules.pro",
      )
    }
  }
}

androidComponents {
  beforeVariants(selector().withFlavor("version" to "full")) { it.enable = palladiumUi != null }
}

dependencies {
  // Android dependencies.
  implementation(libs.androidx.fragment)
  implementation(libs.androidx.core)
  implementation(libs.androidx.coreKtx)
  implementation(libs.androidx.browser)
  implementation(libs.androidx.security.crypto)
  implementation(libs.androidx.work.runtime)
  implementation(libs.androidx.work.runtimeKtx)

  // Kotlin dependencies.
  implementation(libs.kotlinx.serialization.json)
  implementation(libs.kotlinx.coroutines.core)
  runtimeOnly(libs.kotlinx.coroutines.android)
  implementation(libs.kotlin.stdlib)
  implementation(libs.kotlin.reflect)

  // Compose dependencies.
  implementation(platform(libs.androidx.compose.bom))
  implementation(libs.androidx.compose.material3)
  implementation(libs.androidx.compose.material.icons)
  implementation(libs.androidx.compose.ui)
  debugImplementation(libs.androidx.compose.ui.tooling)
  implementation(libs.androidx.compose.ui.toolingPreview)
  implementation(libs.androidx.lifecycle.viewmodel.ktx)
  implementation(libs.androidx.lifecycle.runtime.compose)
  implementation(libs.androidx.activity.compose)
  implementation(libs.androidx.core.splashscreen)
  implementation(libs.androidx.compose.animation)

  // Navigation dependencies.
  implementation(libs.androidx.navigation.compose)
  implementation(libs.androidx.navigation.ui)

  // Supporting libraries.
  implementation(libs.coil.compose)
  implementation(libs.coil.network.okhttp)
  implementation(libs.zxing.core)
  implementation(libs.vico.compose)
  implementation(libs.vico.composeM3)

  // Tailscale dependencies.
  add("fullImplementation", files("libs/libtailscale.aar"))
  add("plainImplementation", files("libs/libtailscale-network.aar"))
  add("headquarterImplementation", files("libs/libtailscale-network.aar"))
  headquarterAgent?.let { agent ->
    val agentDir = gradle.extra["headquarterAgentDir"] as File
    for (abi in headquarterAbis) {
      check(agentDir.resolve("build/jniLibs/$abi/libheadquarter.so").isFile) {
        "Build Headquarter's $abi library with scripts/agent-android.sh before assembling the APK."
      }
    }
    for (variant in agentVariants) add("${variant}Implementation", agent)
  }
  if (palladiumUi != null) add("fullImplementation", palladiumUi)

  // Integration tests.
  androidTestImplementation(platform(libs.androidx.compose.bom))
  androidTestImplementation(libs.androidx.test.runner)
  androidTestImplementation(libs.androidx.test.ext.junit)
  androidTestImplementation(libs.androidx.test.ext.junitKtx)
  androidTestImplementation(libs.androidx.test.espresso.core)
  androidTestImplementation(libs.androidx.test.uiautomator)
  androidTestImplementation(libs.junit)

  // Unit tests.
  testImplementation(libs.junit)
  testImplementation(libs.mockito.core)
  testImplementation(libs.mockito.kotlin)
  testImplementation(libs.kotlinx.coroutines.test)
}

fun getLocalProperty(key: String, defaultValue: String): String {
  return try {
    val properties = Properties()
    project.file("local.properties").inputStream().use(properties::load)
    properties.getProperty(key) ?: defaultValue
  } catch (_: Throwable) {
    defaultValue
  }
}

fun getVersionProperty(key: String): String {
  val versionProperties = Properties()
  project.file("../tailscale.version").inputStream().use(versionProperties::load)

  return versionProperties.getProperty(key).replace(Regex("^\"|\"$"), "")
}

fun computeVersionCode(): Int {
  val baseProperty = project.findProperty("VERSION_CODE_BASE")

  val base = baseProperty?.toString()?.toLong() ?: ((System.currentTimeMillis() / 60_000L) * 10L)

  val platform = if (isTV()) 1 else 0
  return (base + platform).toInt()
}

fun isTV(): Boolean {
  return project.findProperty("PLATFORM")?.toString() == "tv"
}
