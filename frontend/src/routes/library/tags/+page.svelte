<script lang="ts">
	import TagManager from '#lib/components/TagManager.svelte';
</script>

<svelte:head><title>My tags · fbooks</title></svelte:head>

<p><a href="/library">← Your library</a></p>
<h1>My tags</h1>
<p class="muted">Only you can see these. Add them to a book from its Details page.</p>
<TagManager scope="personal" />
