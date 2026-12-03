plugins {
    id("com.android.application") version "9.1.1"
}

val abis = providers.gradleProperty("abis").orElse("arm64-v8a").get().split(',')
val nativeCrate = file("../../crates/weiwan-android")
val jniOutput = layout.buildDirectory.dir("rust/jniLibs")

android {
    namespace = "app.weiwan.player"
    compileSdk = 36
    defaultConfig {
        applicationId = "app.weiwan.player"
        minSdk = 26
        targetSdk = 35
        versionCode = 3
        versionName = "0.3.0"
        ndk.abiFilters.addAll(abis)
    }
    ndkVersion = "30.0.14904198"
    packaging.jniLibs.useLegacyPackaging = true
    buildTypes.named("release") {
        // Personal sideload builds use the developer's local Android signing identity.
        signingConfig = signingConfigs["debug"]
        isMinifyEnabled = true
        isShrinkResources = true
        proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
    }
    sourceSets["main"].jniLibs.directories.add(jniOutput.get().asFile.absolutePath)
    sourceSets["main"].assets.directories.add(layout.buildDirectory.dir("generated/notices").get().asFile.absolutePath)
}

val buildRust by tasks.registering(Exec::class) {
    workingDir(nativeCrate)
    inputs.files(fileTree(nativeCrate) { exclude("target/**") }, fileTree("../../ui"),
        fileTree("../../crates/weiwan-library") { exclude("target/**") },
        fileTree("../../crates/weiwan-domain") { exclude("target/**") },
        fileTree("../../crates/weiwan-persistence") { exclude("target/**") })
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
apply(from = "notices.gradle")
tasks.named("preBuild") { dependsOn(buildRust, "collectNotices") }

dependencies {
    testImplementation("junit:junit:4.13.2")
    implementation("androidx.media3:media3-exoplayer:1.9.2")
    implementation("androidx.media3:media3-session:1.9.2")
}
