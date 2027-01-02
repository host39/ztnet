import com.android.build.api.dsl.AndroidSourceSet

plugins { id("com.android.library") }

val agentDir = gradle.extra["headquarterAgentDir"] as File

android {
  namespace = "com.host39.headquarter.agent"
  compileSdk = 36

  defaultConfig {
    minSdk = 31
    consumerProguardFiles(agentDir.resolve("consumer-rules.pro"))
  }

  // The pinned build script targets AGP 9.5. Use the common source-set API on
  // the host's AGP 9.4 to avoid its failing AndroidLibrarySourceSet cast.
  val sources: NamedDomainObjectContainer<out AndroidSourceSet> = sourceSets
  val main = sources.getByName("main")
  main.setRoot(agentDir.resolve("src/main").absolutePath)
  main.jniLibs.directories.add(agentDir.resolve("build/jniLibs").absolutePath)

  lint {
    warningsAsErrors = true
    abortOnError = true
    disable += setOf("GradleDependency", "AndroidGradlePluginVersion")
  }
}
