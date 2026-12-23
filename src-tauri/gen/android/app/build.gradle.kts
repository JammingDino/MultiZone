import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Release signing (0.17.3). Android identifies an app by its signature, so an
// installable release build needs a real key — and the key must be the *same*
// key every time, or an update cannot be installed over the app it replaces.
//
// Read from `gen/android/keystore.properties`, which is gitignored and written
// by the release workflow from repository secrets. Absent, this is simply not
// configured and `assembleDebug` works exactly as before: a developer who has
// never seen a keystore should not have to make one to run the app on a phone.
val keystoreProperties = Properties().apply {
    val propFile = rootProject.file("keystore.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}
val hasReleaseKey = keystoreProperties.getProperty("storeFile") != null

android {
    compileSdk = 36
    // The NDK that compiled the libraries also strips them. Without this Gradle looks for its own default version and,
    // not finding it (the release runner has another), ships every debug symbol.
    System.getenv("NDK_HOME")?.let { ndkVersion = file(it).name }
    namespace = "com.multizone.desktop"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        manifestPlaceholders["appLabel"] = "@string/app_name"
        applicationId = "com.multizone.desktop"
        // The launcher shortcuts (res/xml/shortcuts.xml) name the package, which a resource file cannot take from the build.
        resValue("string", "app_id", "com.multizone.desktop")
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    signingConfigs {
        if (hasReleaseKey) {
            create("release") {
                storeFile = file(keystoreProperties.getProperty("storeFile"))
                storePassword = keystoreProperties.getProperty("storePassword")
                keyAlias = keystoreProperties.getProperty("keyAlias")
                keyPassword = keystoreProperties.getProperty("password")
            }
        }
    }
    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".dev"
            resValue("string", "app_id", "com.multizone.desktop.dev")
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            // A debug build installs beside the released app as "MultiZone Dev", with its own data.
            versionNameSuffix = "-dev"
            manifestPlaceholders["appLabel"] = "MultiZone Dev"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
        }
        getByName("release") {
            if (hasReleaseKey) signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    // The libraries travel compressed and are unpacked at install: a download of a third of the size.
    packaging { jniLibs.useLegacyPackaging = true }
    kotlinOptions {
        jvmTarget = "1.8"
    }
    buildFeatures {
        buildConfig = true
    }
}

// Debug builds keep their symbols. Set per variant: a `packaging` block inside a build type is the whole app's, and kept
// them in the release too.
androidComponents {
    onVariants(selector().withBuildType("debug")) { it.packaging.jniLibs.keepDebugSymbols.add("**/*.so") }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = "tauri.build.gradle.kts")