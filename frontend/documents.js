export function createDocuments({invoke,t,notify,config}){
 const $=id=>document.getElementById(id);let file=null,busy=false,id=null,done=null,progress=null,cancelled=false,languages=null,saved=false;
 const encode=()=>new Promise((resolve,reject)=>{const r=new FileReader();r.onload=()=>resolve(String(r.result).split(',')[1]);r.onerror=()=>reject(t('Datei konnte nicht gelesen werden.'));r.readAsDataURL(file);});
 function refresh(){const now=config(),c=busy&&languages?languages:now;
  // A finished document can be translated again once another language is chosen.
  const again=!!done&&!!languages&&(now.source!==languages.source||now.target!==languages.target);
  $('document-source-language').textContent=c.sourceLabel;$('document-target-language').textContent=c.targetLabel;for(const id of ['document-source-language','document-target-language'])$(id).disabled=busy;$('document-upload').disabled=busy;$('document-start').disabled=!file||busy;$('document-cancel').hidden=!busy;$('document-save').hidden=!done;$('document-start').hidden=!!done&&!again;$('document-open-original').hidden=!saved;$('document-open-translation').hidden=!saved;$('document-filename').textContent=file?.name||'';
  // The share of texts is known once the document has been read; until then the bar runs.
  const percent=busy&&progress?.total?Math.min(100,Math.round(100*progress.count/progress.total)):null;
  $('document-status').textContent=busy?(progress?t('Übersetze: {count} Textbereiche · {characters} Zeichen',progress)+(percent===null?'':` · ${percent} %`):t('Dokument wird verarbeitet …')):done?t('Dokument ist bereit zum Speichern.'):t('Die Datei wird lokal verarbeitet. Nur der Text wird an den gewählten Übersetzungsdienst gesendet.');
  const bar=$('document-progress');bar.hidden=!busy;bar.classList.toggle('running',percent===null);bar.firstElementChild.style.width=percent===null?'':`${percent}%`;if(percent===null)bar.removeAttribute('aria-valuenow');else bar.setAttribute('aria-valuenow',percent);
  $('document-drop').setAttribute('aria-busy',String(busy));}
 function choose(next){if(busy||!next)return;if(!/\.(pdf|docx|pptx)$/i.test(next.name)){notify(t('Bitte PDF, DOCX oder PPTX auswählen.'));return;}if(next.size>32*1024*1024){notify(t('Maximal 32 MB pro Dokument.'));return;}file=next;done=null;progress=null;languages=null;saved=false;refresh();}
 $('document-upload').onclick=()=>$('document-input').click();$('document-input').onchange=()=>{choose($('document-input').files[0]);$('document-input').value='';};
 const drop=$('document-drop');for(const event of ['dragover','dragleave','drop'])drop.addEventListener(event,e=>{e.preventDefault();drop.classList.toggle('dragging',event==='dragover');if(event==='drop')choose(e.dataTransfer.files[0]);});
 $('document-start').onclick=async()=>{if(!file||busy)return;busy=true;done=null;progress=null;cancelled=false;saved=false;languages={...config()};id=crypto.randomUUID();const current=id;const {source,target}=languages;refresh();try{const encoded=await encode();if(cancelled)return;const result=await invoke('translate_document',{id:current,name:file.name,encoded,source,target});if(!cancelled)done=result;}catch(e){if(!cancelled)notify(String(e));}finally{busy=false;refresh();}};
 $('document-cancel').onclick=()=>{cancelled=true;invoke('cancel_document',{id}).catch(e=>notify(String(e)));};
 $('document-save').onclick=async()=>{if(!done)return;const button=$('document-save');button.disabled=true;try{if(await invoke('save_document',{id:done.id})){saved=true;notify(t('Dokument gespeichert.'));}}catch(e){notify(String(e));}finally{button.disabled=false;refresh();}};
 $('document-open-translation').onclick=()=>{if(done)invoke('open_saved_document',{id:done.id}).catch(e=>notify(String(e)));};
 $('document-open-original').onclick=async()=>{if(!file)return;try{await invoke('open_original_document',{name:file.name,encoded:await encode()});}catch(e){notify(String(e));}};
 return {refresh,choose,progress(payload){if(busy&&payload.id===id){progress={count:payload.completed,total:payload.total,characters:payload.characters};refresh();}}};
}
