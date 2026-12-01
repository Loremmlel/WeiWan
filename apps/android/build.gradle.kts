plugins {
    id("com.android.application") version "9.1.1"
}

val abis = providers.gradleProperty("abis").orElse("arm64-v8a").get().split(',')
val probe = providers.gradleProperty("m0Probe").orElse("false").get().toBooleanStrict()
val nativeCrate = file("../../crates/weiwan-android")
val jniOutput = layout.buildDirectory.dir("rust/jniLibs")

android {
    namespace = "app.weiwan.player"
    compileSdk = 36
    defaultConfig {
        applicationId = "app.weiwan.player"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0-m0"
        buildConfigField("boolean", "M0_PROBE", probe.toString())
        ndk.abiFilters.addAll(abis)
    }
    ndkVersion = "30.0.14904198"
    buildFeatures.buildConfig = true
    if (probe) buildTypes["release"].signingConfig = signingConfigs["debug"]
    sourceSets["main"].jniLibs.directories.add(jniOutput.get().asFile.absolutePath)
}

val buildRust by tasks.registering(Exec::class) {
    workingDir(nativeCrate)
    inputs.files(fileTree(nativeCrate) { exclude("target/**") }, fileTree("../../ui"),
        fileTree("../../crates/weiwan-library") { exclude("target/**") })
    inputs.property("abis", abis)
    inputs.property("ndkVersion", android.ndkVersion!!)
    outputs.dir(jniOutput)
    environment("ANDROID_NDK_HOME", androidComponents.sdkComponents.ndkDirectory.get().asFile)
    environment("NDK_HOME", androidComponents.sdkComponents.ndkDirectory.get().asFile)
    environment("ANDROID_JAR", androidComponents.sdkComponents.sdkDirectory.get().file("platforms/android-36/android.jar").asFile)
    environment("ANDROID_BUILD_TOOLS_VERSION", "36.0.0")
    environment("CARGO_TARGET_DIR", file("../../target/android"))
    commandLine(listOf("cargo", "ndk", "--platform", "26") + abis.flatMap { listOf("-t", it) } +
        listOf("-o", jniOutput.get().asFile.absolutePath, "build", "--release", "--locked"))
}
tasks.named("preBuild") { dependsOn(buildRust) }

dependencies {
    testImplementation("junit:junit:4.13.2")
    implementation("androidx.media3:media3-exoplayer:1.9.2")
    implementation("androidx.media3:media3-session:1.9.2")
}
