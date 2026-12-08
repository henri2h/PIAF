import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "dev.piaf.app"
    compileSdk {
        version = release(36) {
            minorApiLevel = 1
        }
    }

    defaultConfig {
        applicationId = "dev.piaf.app"
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "1.0"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // Phones only: no x86 emulator / Chromebook builds.
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        viewBinding = true
    }
}

tasks.register<Exec>("buildRustLibrary") {
    workingDir("../..")
    val androidHome = System.getenv("ANDROID_HOME")
        ?: System.getenv("ANDROID_SDK_ROOT")
        ?: run {
            val localProps = Properties()
            val localPropsFile = rootProject.file("local.properties")
            if (localPropsFile.exists()) localProps.load(localPropsFile.inputStream())
            localProps.getProperty("sdk.dir") ?: ""
        }
    environment("ANDROID_HOME", androidHome)
    // Any platform's android.jar does (mundy's build script): the newest installed.
    val androidJar = File(androidHome, "platforms").listFiles()
        ?.filter { File(it, "android.jar").exists() }
        ?.maxByOrNull { it.name.removePrefix("android-").split('.').map { p -> p.toIntOrNull() ?: 0 }.let { v -> v[0] * 100 + v.getOrElse(1) { 0 } } }
        ?.let { File(it, "android.jar").path }
        ?: "$androidHome/platforms/android-36/android.jar"
    environment("ANDROID_JAR", androidJar)
    // arm64 only. Release APKs fully optimised; debug APKs (`just`) with the
    // incremental `android-dev` profile (see Cargo.toml).
    val releaseBuild = gradle.startParameter.taskNames.any { it.contains("Release", ignoreCase = true) }
    val targets = listOf("-t", "arm64-v8a")
    val profile = if (releaseBuild) listOf("--release") else listOf("--profile", "android-dev")
    commandLine(
        listOf("cargo", "ndk", "-o", "AndroidApp/app/src/main/jniLibs/") +
            targets + listOf("--platform", "31", "build", "--lib") + profile
    )
}

tasks.named("preBuild") {
    dependsOn("buildRustLibrary")
}

// rustls-platform-verifier's Kotlin component must be the version of the
// `rustls-platform-verifier-android` crate in Cargo.lock.
val rustlsPlatformVerifierVersion: String = run {
    val lines = rootProject.file("../Cargo.lock").readLines()
    val start = lines.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
    require(start >= 0) { "rustls-platform-verifier-android not found in Cargo.lock" }
    lines.drop(start + 1).first { it.trim().startsWith("version = ") }
        .substringAfter('"').substringBefore('"')
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.appcompat)
    implementation(libs.material)
    implementation(libs.androidx.constraintlayout)
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.espresso.core)
    implementation(libs.androidx.startup.runtime)
    implementation(libs.unifiedpush.connector)
    implementation("androidx.media3:media3-exoplayer:1.6.1")
    implementation("androidx.media3:media3-ui:1.6.1")
    implementation("org.rustls:rustls-platform-verifier:$rustlsPlatformVerifierVersion")
}
