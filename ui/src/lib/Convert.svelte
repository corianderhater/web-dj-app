<script lang="ts">
  import { app } from './app.svelte'
  import type { SoulseekSettings } from './types'

  const s = $derived(app.snap.settings.soulseek)
  const f = $derived(app.snap.soulseek.ffmpeg)
  const save = (convert: string) => app.saveSettings({ soulseek: { ...s, convert: (convert || null) as SoulseekSettings['convert'] } })
</script>

<div class="convert">
  <label title="FLAC, WAV and other lossless files are converted after the download, and only the converted file is kept. MP3s and other compressed files stay as they are.">
    Convert lossless to
    <select value={s.convert ?? ''} onchange={(e) => save(e.currentTarget.value)}>
      <option value="">Do not convert</option><option value="mp3">MP3, 320 kbps</option><option value="aiff">AIFF</option>
    </select>
  </label>
  {#if s.convert}
    {#if f.state === 'missing'}
      <button type="button" title="Converting needs FFmpeg, a free program. It is downloaded once from the internet, about 100 MB. Until then files are kept as they are." onclick={() => app.call('get_ffmpeg')}>Get FFmpeg</button>
    {:else if f.state === 'loading'}
      <span role="status">Getting FFmpeg, {f.percent}%</span>
    {/if}
  {/if}
</div>

<style>
  .convert, label { display: flex; align-items: center; gap: 6px; white-space: nowrap; }
</style>
