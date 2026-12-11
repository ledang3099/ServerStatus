<template>
  <!-- Modified in this fork: distinguishes first load, no nodes and server unreachable -->
  <p class="error" v-if="state === 'loading'">正在加载节点数据…</p>
  <p class="error empty" v-else-if="state === 'empty'">暂无节点：还没有服务器上报数据。</p>
  <p class="error down" v-else-if="state === 'error'">服务暂时不可达，页面显示的是最后一次获取的数据，正在重试…</p>
</template>
<script lang="ts">
import { defineComponent } from 'vue';

export default defineComponent({
  name: 'TheError',
  props: {
    state: { type: String, default: 'loading' }
  }
});
</script>
<style>
p.error {
  text-align: center;
  color: #616366;
  margin: 1rem 0 0;
}
p.error.down {
  color: #b91c1c;
}
</style>
