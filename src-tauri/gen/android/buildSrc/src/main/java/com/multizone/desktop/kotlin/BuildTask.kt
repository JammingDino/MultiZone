import java.io.File
import org.apache.tools.ant.taskdefs.condition.Os
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.logging.LogLevel
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.TaskAction

open class BuildTask : DefaultTask() {
    @Input
    var rootDirRel: String? = null
    @Input
    var target: String? = null
    @Input
    var release: Boolean? = null

    @TaskAction
    fun assemble() {
        val executable = """npm""";
        try {
            runTauriCli(executable)
        } catch (e: Exception) {
            if (Os.isFamily(Os.FAMILY_WINDOWS)) {
                // Try different Windows-specific extensions
                val fallbacks = listOf(
                    "$executable.exe",
                    "$executable.cmd",
                    "$executable.bat",
                )
                
                var lastException: Exception = e
                for (fallback in fallbacks) {
                    try {
                        runTauriCli(fallback)
                        return
                    } catch (fallbackException: Exception) {
                        lastException = fallbackException
                    }
                }
                throw lastException
            } else {
                throw e;
            }
        }
    }

    fun runTauriCli(executable: String) {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")
        val args = listOf("run", "--", "tauri", "android", "android-studio-script");

        // Tauri's build scripts and its asset macro write these files and have cargo watch them. Cargo dates a
        // build from its start, so on a fresh checkout they look edited since, and the target that
        // `tauri android build` compiled just before this would be compiled a second time.
        val profile = if (release) "release" else "debug"
        val builds = File(project.projectDir, "$rootDirRel/target").listFiles().orEmpty().map { File(it, "$profile/build") }
        val macroFile = Regex("[0-9a-f]{64}(\\.\\w+)?") // named by what is in them
        val written = project.files("tauri.build.gradle.kts", project.rootProject.file("tauri.settings.gradle")) +
            project.fileTree("src/main/java") { include("**/generated/*") } +
            project.files(builds.map { project.fileTree(it) { include("multizone*/**") } }).filter { macroFile.matches(it.name) }
        written.forEach { it.setLastModified(it.lastModified() - 86_400_000) }

        project.exec {
            workingDir(File(project.projectDir, rootDirRel))
            executable(executable)
            args(args)
            if (project.logger.isEnabled(LogLevel.DEBUG)) {
                args("-vv")
            } else if (project.logger.isEnabled(LogLevel.INFO)) {
                args("-v")
            }
            if (release) {
                args("--release")
            }
            args(listOf("--target", target))
        }.assertNormalExitValue()
    }
}