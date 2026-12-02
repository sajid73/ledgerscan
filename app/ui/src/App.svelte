<script lang="ts">
  import { loadApi, isMock, errorText, type Api } from './lib/api';
  import Home from './views/Home.svelte';
  import BookView from './views/BookView.svelte';
  import ScanSession from './views/ScanSession.svelte';
  import Verify from './views/Verify.svelte';
  import Settings from './views/Settings.svelte';
  import type { SortKey } from './lib/types';

  type View = 'home' | 'book' | 'scan' | 'verify' | 'settings';
  let api = $state<Api | null>(null);
  let view = $state<View>('home');
  let bookName = $state('');
  let pageId = $state<number | null>(null);
  let sort = $state<SortKey>('page_no');
  let back = $state<View>('home');
  let toast = $state<{ text: string; bad: boolean } | null>(null);
  let timer: ReturnType<typeof setTimeout>;

  loadApi().then((a) => (api = a));

  function notify(text: string, bad = false) {
    toast = { text, bad };
    clearTimeout(timer);
    timer = setTimeout(() => (toast = null), bad ? 7000 : 3500);
  }
  function fail(e: unknown) { notify(errorText(e), true); }
  function go(v: View, opts: { page?: number | null; book?: string } = {}) {
    if (v === 'settings') back = view === 'settings' ? back : view;
    if (opts.book !== undefined) bookName = opts.book;
    if (opts.page !== undefined) pageId = opts.page;
    view = v;
  }
</script>

{#if !api}
  <div class="content"><span class="spin"></span> Starting…</div>
{:else}
  {#if isMock()}<div class="banner info" style="margin:0; border-radius:0">Preview mode: demo data, no scanner and no Gemini. The real app uses your scanner and your API keys.</div>{/if}
  <div class="page" style="height:{isMock() ? 'calc(100% - 37px)' : '100%'}">
    {#if view === 'home'}
      <Home {api} {notify} {fail} {go} />
    {:else if view === 'book'}
      <BookView {api} {notify} {fail} {go} {bookName} bind:sort />
    {:else if view === 'scan'}
      <ScanSession {api} {notify} {fail} {go} {bookName} />
    {:else if view === 'verify'}
      <Verify {api} {notify} {fail} {go} {bookName} {pageId} {sort} {back} />
    {:else if view === 'settings'}
      <Settings {api} {notify} {fail} onback={() => (view = back)} />
    {/if}
  </div>
{/if}
{#if toast}<div class="toast" class:bad={toast.bad} role="status">{toast.text}</div>{/if}
