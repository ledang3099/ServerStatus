<template>
  <div id="cards">
    <div class="ui doubling three column grid">
      <!-- Modified in this fork: display-group headings, stable keys -->
      <template v-for="(server, index) of servers" :key="server.name">
        <div v-if="groupStart(index)" class="sixteen wide column group-title">{{ server.group || '未分组' }}</div>
        <CardItem :server="server"/>
      </template>
    </div>
  </div>
</template>

<script lang="ts">
import { defineComponent, PropType } from 'vue';
import CardItem from '@/components/CardItem.vue';
import { StatusItem } from '@/types';

export default defineComponent({
  name: 'ServersCard',
  props: {
    servers: Array as PropType<Array<StatusItem>>
  },
  components: {
    CardItem
  },
  setup(props) {
    const groupStart = (i: number): boolean => {
      const list = (props.servers || []) as Array<StatusItem>;
      if (!list.some(s => s.group)) return false;
      return i === 0 || list[i - 1].group !== list[i].group;
    };
    return { groupStart };
  }
});
</script>

<style>
#cards .group-title {
  font-weight: 600;
  color: #4b5563;
  padding-bottom: 0 !important;
}

#cards {
  padding-top: 3.4rem;
  padding-bottom: 3.5rem;
}

@media only screen and (max-width: 767px) {
  #cards .column {
    width: 100% !important;
    margin: 0 auto !important;
  }
}
</style>
