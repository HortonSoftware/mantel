import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins { id("com.android.application") }

android {
    namespace = "app.mantel.phone"
    compileSdk = 37
    // Said here, or Gradle takes another one and installs it.
    buildToolsVersion = "37.0.0"
    defaultConfig {
        applicationId = "app.mantel.phone"
        // Android 13. The light sleep can be asked about from here on.
        minSdk = 33
        targetSdk = 37
        versionCode = 2
        versionName = "0.2.0"
    }
    buildTypes {
        release {
            // Android's own key for tests, in the folder of the user and not in this one. Whoever installs it does so by hand.
            signingConfig = signingConfigs.getByName("debug")
            isMinifyEnabled = false
            // Not where it was built from.
            vcsInfo.include = false
        }
    }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    // Nothing in the file about how it was built.
    dependenciesInfo { includeInApk = false; includeInBundle = false }
}
kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17; allWarningsAsErrors = true } }

dependencies { implementation(project(":link")) }
