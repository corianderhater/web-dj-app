const ua = navigator.userAgent
/** An iPhone or iPad. iPads say that they are Macs, which have no touch screen. */
export const ios = /iPhone|iPad|iPod/.test(ua) || (ua.includes('Macintosh') && navigator.maxTouchPoints > 1)
