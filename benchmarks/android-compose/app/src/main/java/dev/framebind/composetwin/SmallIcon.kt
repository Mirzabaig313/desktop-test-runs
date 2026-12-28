package dev.framebind.composetwin

class SmallIcon(private val named: () -> Int, private val fallback: Int) {
    val id: Int by lazy {
        val app = named()
        if (app != 0) app else fallback
    }
}
