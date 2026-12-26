import { mount } from 'svelte'
import './app.css'
import './themes.css'
import './wood.css'
import './water.css'
import App from './App.svelte'
import { ios } from './lib/device'

if (ios) {
  document.documentElement.classList.add('ios')
  // Until there is a layout for phones, the whole window is shown, scaled down.
  document.querySelector<HTMLMetaElement>('meta[name=viewport]')!.content = 'width=1180'
}

mount(App, { target: document.getElementById('app')! })
