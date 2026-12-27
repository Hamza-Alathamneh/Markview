window.addEventListener('load', () => parent.postMessage({type:'test-frame-loaded',href:location.href}, '*'));window.addEventListener('message', ev => {
          if (ev.data?.type !== 'test-locate-link') return;
          const a = [...document.querySelectorAll('a')].find(a => a.textContent === ev.data.label);
          if (a) { const r=a.getBoundingClientRect(); parent.postMessage({type:'test-link-coordinates',href:a.getAttribute('href'),x:r.x+r.width/2,y:r.y+r.height/2}, '*'); }
        });
