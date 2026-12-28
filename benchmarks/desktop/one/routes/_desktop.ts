import { defineDesktop } from 'one/desktop'

export default defineDesktop({
  lastWindowClosed: 'quit',
  windows: {
    main: { route: '/', title: 'Dashboard', size: [1200, 800], restore: false },
  },
})
