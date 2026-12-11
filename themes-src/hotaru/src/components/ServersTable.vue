<template>
  <table class="ui basic unstackable table" id="table">
    <thead>
    <tr>
      <th id="status4">运行状态</th>
      <th id="alias">节点名</th>
      <th id="type">类型</th>
      <th id="location">服务器位置</th>
      <th id="uptime">在线时间</th>
      <th id="load_5">负载</th>
      <th id="network">网络(B/s) ↓|↑</th>
      <th id="traffic">流量(B) ↓|↑</th>
      <th id="cpu">CPU</th>
      <th id="ram">内存</th>
      <th id="hdd">硬盘</th>
    </tr>
    </thead>
    <tbody id="servers">
    <!-- Modified in this fork: display-group headings, stable keys -->
    <template v-for="(server, index) of servers" :key="server.name">
      <tr v-if="groupStart(index)" class="group-row">
        <td colspan="11">{{ server.group || '未分组' }}</td>
      </tr>
      <table-item :server="server"/>
    </template>
    </tbody>
  </table>
</template>
<script lang="ts">
import { defineComponent, PropType } from 'vue';
import TableItem from '@/components/TableItem.vue';
import { StatusItem } from '@/types';

export default defineComponent({
  name: 'ServersTable',
  props: {
    servers: {
      type: Array as PropType<Array<StatusItem>>,
      default: () => ([])
    }
  },
  components: {
    TableItem
  },
  setup(props) {
    const groupStart = (i: number): boolean => {
      const list = props.servers as Array<StatusItem>;
      if (!list.some(s => s.group)) return false;
      return i === 0 || list[i - 1].group !== list[i].group;
    };
    return { groupStart };
  }
});
</script>
<style>
#table {
  font-size: 1rem;
  border: none;
  text-align: center;
  vertical-align: middle;
}

#table tr.group-row td {
  text-align: left;
  font-weight: 600;
  color: #4b5563;
  background: rgba(0, 0, 0, .03);
  padding: .5em 1em;
}

#table thead tr th {
  color: #9da2a6;
  white-space: nowrap;
}
</style>
