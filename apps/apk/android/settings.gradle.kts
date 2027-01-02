pluginManagement {
  repositories {
    google()
    mavenCentral()
    gradlePluginPortal()
  }
}

plugins { id("org.gradle.toolchains.foojay-resolver-convention") version "1.0.0" }

rootProject.name = "android"

dependencyResolutionManagement {
  repositories {
    google()
    mavenCentral()
  }
}

providers.environmentVariable("PALLADIUM_ANDROID_SOURCE").orNull?.let { checkout ->
  val pinned = file("../palladium.pin").readText().trim()
  val revision =
      providers
          .exec { commandLine("git", "-C", checkout, "rev-parse", "HEAD") }
          .standardOutput
          .asText
          .get()
          .trim()
  check(revision == pinned) { "PALLADIUM_ANDROID_SOURCE must be at the revision in palladium.pin." }
  val library = file(checkout).resolve("apps/apk/android/firewall-ui")
  check(library.resolve("build.gradle.kts").isFile) {
    "PALLADIUM_ANDROID_SOURCE must point to a Palladium checkout."
  }
  include(":palladium-firewall-ui")
  project(":palladium-firewall-ui").projectDir = library
}

providers.environmentVariable("HEADQUARTER_ANDROID_SOURCE").orNull?.let { checkout ->
  val pinned = file("../headquarter.pin").readText().trim()
  val revision =
      providers
          .exec { commandLine("git", "-C", checkout, "rev-parse", "HEAD") }
          .standardOutput
          .asText
          .get()
          .trim()
  check(revision == pinned) {
    "HEADQUARTER_ANDROID_SOURCE must be at the revision in headquarter.pin."
  }
  val library = file(checkout).resolve("apps/agent-android/agent")
  check(library.resolve("src/main/AndroidManifest.xml").isFile) {
    "HEADQUARTER_ANDROID_SOURCE must point to a Headquarter checkout."
  }
  gradle.extra["headquarterAgentDir"] = library
  include(":headquarter-agent")
}
