const ua = navigator.userAgent
/** An iPhone or iPad. iPads say that they are Macs, which have no touch screen. */
export const ios = /iPhone|iPad|iPod/.test(ua) || (ua.includes('Macintosh') && navigator.maxTouchPoints > 1)
/** This is the version that runs in a browser, built with `npm run build:web`. */
export const web = import.meta.env.MODE === 'web'
