//! Contadores de GPU do kernel do Windows (D3DKMT), a mesma fonte do Gerenciador de Tarefas.
//!
//! Funcionam com qualquer driver WDDM, sem administrador e sem acordar uma GPU suspensa.

use bira_core::{CollectError, Result};
use windows_sys::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERADDRESS, D3DKMT_ADAPTERINFO, D3DKMT_CLOSEADAPTER,
        D3DKMT_ENUMADAPTERS2, D3DKMT_GPUVERSION, D3DKMT_NODE_PERFDATA, D3DKMT_NODEMETADATA,
        D3DKMT_QUERYADAPTERINFO, D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER,
        D3DKMT_QUERYSTATISTICS_NODE, D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE,
        D3DKMT_SEGMENTSIZEINFO, D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo,
        D3DKMTQueryStatistics, DXGK_ENGINE_TYPE_3D, KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA,
        KMTQAITYPE_ADAPTERTYPE, KMTQAITYPE_GETSEGMENTSIZE, KMTQAITYPE_NODEMETADATA, KMTQAITYPE_NODEPERFDATA,
        KMTQUERYADAPTERINFOTYPE, KMTQUITYPE_GPUVERSION,
    },
    Win32::Foundation::{LUID, NTSTATUS},
};

use crate::{pci, win::narrow};

/// Bits de `D3DKMT_ADAPTERTYPE`.
const SOFTWARE: u32 = 1 << 2;
const HYBRID_DISCRETE: u32 = 1 << 4;
const HYBRID_INTEGRATED: u32 = 1 << 5;

/// Uma GPU aberta no kernel; fecha ao sair de escopo.
pub struct Adapter {
    handle: u32,
    luid: LUID,
    nodes: u32,
    segments: u32,
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // SAFETY: o handle veio de D3DKMTEnumAdapters2 e só é fechado aqui.
        unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.handle }) };
    }
}

/// Bytes residentes na memória da placa e na RAM.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Usage {
    pub dedicated: u64,
    pub shared: u64,
}

fn check(name: &str, status: NTSTATUS) -> Result<()> {
    if status >= 0 {
        return Ok(());
    }
    Err(CollectError::Api { name: name.to_owned(), detail: format!("NTSTATUS 0x{status:08X}") })
}

impl Adapter {
    /// A GPU no endereço PCI dado.
    pub fn open(address: &str) -> Result<Option<Self>> {
        const MAX: usize = 64;
        let mut list = [D3DKMT_ADAPTERINFO::default(); MAX];
        let mut request = D3DKMT_ENUMADAPTERS2 { NumAdapters: MAX as u32, pAdapters: list.as_mut_ptr() };
        // SAFETY: `pAdapters` aponta para `MAX` elementos.
        check("D3DKMTEnumAdapters2", unsafe { D3DKMTEnumAdapters2(&mut request) })?;
        // Todos viram `Adapter` para que os handles dos que não servem também sejam fechados.
        let all: Vec<Self> = list[..(request.NumAdapters as usize).min(MAX)]
            .iter()
            .map(|a| Self { handle: a.hAdapter, luid: a.AdapterLuid, nodes: 0, segments: 0 })
            .collect();
        let Some(mut found) =
            all.into_iter().find(|a| a.kind() & SOFTWARE == 0 && a.address().as_deref() == Some(address))
        else {
            return Ok(None);
        };
        let statistics = found.statistics(D3DKMT_QUERYSTATISTICS_ADAPTER, 0)?;
        // SAFETY: a consulta ADAPTER preenche este membro da união.
        let info = unsafe { statistics.QueryResult.AdapterInformation };
        (found.nodes, found.segments) = (info.NodeCount, info.NbSegments);
        Ok(Some(found))
    }

    fn query<T: Copy>(&self, kind: KMTQUERYADAPTERINFOTYPE, mut data: T) -> Result<T> {
        let mut request = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.handle,
            Type: kind,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        // SAFETY: o buffer é `data`, com o tamanho informado; os tipos usados aceitam qualquer valor.
        check("D3DKMTQueryAdapterInfo", unsafe { D3DKMTQueryAdapterInfo(&mut request) })?;
        Ok(data)
    }

    fn kind(&self) -> u32 {
        self.query(KMTQAITYPE_ADAPTERTYPE, 0_u32).unwrap_or(SOFTWARE)
    }

    fn address(&self) -> Option<String> {
        let a = self.query(KMTQAITYPE_ADAPTERADDRESS, D3DKMT_ADAPTERADDRESS::default()).ok()?;
        Some(pci::address(a.BusNumber, a.DeviceNumber, a.FunctionNumber))
    }

    /// Só é conhecido em máquinas com gráficos híbridos.
    pub fn integrated(&self) -> Option<bool> {
        match self.kind() {
            k if k & HYBRID_INTEGRATED != 0 => Some(true),
            k if k & HYBRID_DISCRETE != 0 => Some(false),
            _ => None,
        }
    }

    pub fn dedicated_bytes(&self) -> Result<u64> {
        let sizes = self.query(KMTQAITYPE_GETSEGMENTSIZE, D3DKMT_SEGMENTSIZEINFO::default())?;
        Ok(sizes.DedicatedVideoMemorySize)
    }

    pub fn bios(&self) -> Option<String> {
        let version = self.query(KMTQUITYPE_GPUVERSION, D3DKMT_GPUVERSION::default()).ok()?;
        Some(narrow(&version.BiosVersion)).filter(|v| !v.is_empty())
    }

    pub fn performance(&self) -> Result<D3DKMT_ADAPTER_PERFDATA> {
        self.query(KMTQAITYPE_ADAPTERPERFDATA, D3DKMT_ADAPTER_PERFDATA::default())
    }

    /// Clock atual e máximo, em Hz, da engine 3D. Zero quando o driver não informa.
    pub fn core_clock(&self) -> (u64, u64) {
        (0..self.nodes)
            .filter(|node| {
                // Os 16 bits altos são o índice da placa em conjuntos SLI ou CrossFire.
                let request = D3DKMT_NODEMETADATA { NodeOrdinalAndAdapterIndex: *node, ..Default::default() };
                self.query(KMTQAITYPE_NODEMETADATA, request)
                    .is_ok_and(|m| m.NodeData.EngineType == DXGK_ENGINE_TYPE_3D)
            })
            .filter_map(|node| {
                let request = D3DKMT_NODE_PERFDATA { NodeOrdinal: node, ..Default::default() };
                self.query(KMTQAITYPE_NODEPERFDATA, request).ok()
            })
            .fold((0, 0), |(now, max), p| (now.max(p.Frequency), max.max(p.MaxFrequency)))
    }

    fn statistics(&self, kind: D3DKMT_QUERYSTATISTICS_TYPE, index: u32) -> Result<D3DKMT_QUERYSTATISTICS> {
        let mut request = D3DKMT_QUERYSTATISTICS { Type: kind, AdapterLuid: self.luid, ..Default::default() };
        // Nó e segmento ocupam o mesmo lugar na união.
        request.Anonymous.QueryNode.NodeId = index;
        // SAFETY: a função escreve em `QueryResult`, por isso o ponteiro nasce mutável apesar da assinatura.
        let status = unsafe { D3DKMTQueryStatistics((&raw mut request).cast_const()) };
        check("D3DKMTQueryStatistics", status)?;
        Ok(request)
    }

    /// Tempo ocupado de cada engine desde o boot, em unidades de 100 ns.
    pub fn running_time(&self) -> Result<Vec<i64>> {
        (0..self.nodes)
            .map(|node| {
                let result = self.statistics(D3DKMT_QUERYSTATISTICS_NODE, node)?.QueryResult;
                // SAFETY: a consulta NODE preenche este membro da união.
                Ok(unsafe { result.NodeInformation }.GlobalInformation.RunningTime)
            })
            .collect()
    }

    pub fn memory(&self) -> Result<Usage> {
        let mut usage = Usage::default();
        for segment in 0..self.segments {
            let result = self.statistics(D3DKMT_QUERYSTATISTICS_SEGMENT, segment)?.QueryResult;
            // SAFETY: a consulta SEGMENT preenche este membro da união.
            let info = unsafe { result.SegmentInformation };
            // Abertura é uma janela para a RAM do sistema.
            *(if info.Aperture == 0 { &mut usage.dedicated } else { &mut usage.shared }) +=
                info.BytesResident;
        }
        Ok(usage)
    }
}
